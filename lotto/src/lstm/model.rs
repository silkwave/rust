//! LSTM 게이트, Dense 출력층, BPTT 역전파와 Adam 최적화를 구현합니다.

use rand::Rng;
use rand::rngs::StdRng;

use super::evaluation::bce_and_hits;
use super::model_io::ModelWeights;
use super::*;

#[inline]
fn sigmoid(x: f32) -> f32 {
    if x >= 0.0 {
        1.0 / (1.0 + (-x).exp())
    } else {
        let e = x.exp();
        e / (1.0 + e)
    }
}

#[derive(Clone)]
struct ParamTensor {
    data: Vec<f32>,
    grad: Vec<f32>,
    m: Vec<f32>,
    v: Vec<f32>,
}

impl ParamTensor {
    fn from_data(data: Vec<f32>) -> Self {
        let len = data.len();
        Self {
            data,
            grad: vec![0.0; len],
            m: vec![0.0; len],
            v: vec![0.0; len],
        }
    }

    fn zeros(len: usize) -> Self {
        Self::from_data(vec![0.0; len])
    }

    fn glorot_uniform(fan_in: usize, fan_out: usize, rng: &mut impl Rng) -> Self {
        let limit = (6.0_f32 / (fan_in + fan_out) as f32).sqrt();
        let len = fan_in * fan_out;
        let data = (0..len).map(|_| rng.gen_range(-limit..=limit)).collect();
        Self::from_data(data)
    }

    fn zero_grad(&mut self) {
        self.grad.fill(0.0);
    }

    fn adam_step(
        &mut self,
        lr: f32,
        beta1: f32,
        beta2: f32,
        eps: f32,
        weight_decay: f32,
        step: u32,
    ) {
        let bias_corr1 = 1.0 - beta1.powi(step as i32);
        let bias_corr2 = 1.0 - beta2.powi(step as i32);
        let decay_factor = 1.0 - lr * weight_decay;

        for (((w, g), m), v) in self
            .data
            .iter_mut()
            .zip(self.grad.iter())
            .zip(self.m.iter_mut())
            .zip(self.v.iter_mut())
        {
            if weight_decay > 0.0 {
                *w *= decay_factor;
            }
            *m = beta1 * *m + (1.0 - beta1) * *g;
            *v = beta2 * *v + (1.0 - beta2) * (*g * *g);
            let m_hat = *m / bias_corr1;
            let v_hat = *v / bias_corr2;
            *w -= lr * m_hat / (v_hat.sqrt() + eps);
        }
    }

    fn snapshot(&self) -> Vec<f32> {
        self.data.clone()
    }

    fn restore(&mut self, snapshot: &[f32]) {
        self.data.copy_from_slice(snapshot);
    }
}

struct GateParams {
    w: ParamTensor,
    u: ParamTensor,
    b: ParamTensor,
}

impl GateParams {
    fn new(input_size: usize, hidden_size: usize, bias_init: f32, rng: &mut impl Rng) -> Self {
        let mut b = ParamTensor::zeros(hidden_size);
        b.data.fill(bias_init);
        Self {
            w: ParamTensor::glorot_uniform(input_size, hidden_size, rng),
            u: ParamTensor::glorot_uniform(hidden_size, hidden_size, rng),
            b,
        }
    }

    fn zero_grad(&mut self) {
        self.w.zero_grad();
        self.u.zero_grad();
        self.b.zero_grad();
    }

    fn adam_step(
        &mut self,
        lr: f32,
        beta1: f32,
        beta2: f32,
        eps: f32,
        weight_decay: f32,
        step: u32,
    ) {
        self.w.adam_step(lr, beta1, beta2, eps, weight_decay, step);
        self.u.adam_step(lr, beta1, beta2, eps, weight_decay, step);
        self.b.adam_step(lr, beta1, beta2, eps, 0.0, step);
    }

    fn snapshot(&self) -> (Vec<f32>, Vec<f32>, Vec<f32>) {
        (self.w.snapshot(), self.u.snapshot(), self.b.snapshot())
    }

    fn restore(&mut self, snap: &(Vec<f32>, Vec<f32>, Vec<f32>)) {
        self.w.restore(&snap.0);
        self.u.restore(&snap.1);
        self.b.restore(&snap.2);
    }

    fn param_count(&self) -> usize {
        self.w.data.len() + self.u.data.len() + self.b.data.len()
    }
}

struct StepCache {
    h_prev: [f32; HIDDEN_SIZE],
    c_prev: [f32; HIDDEN_SIZE],
    i_gate: [f32; HIDDEN_SIZE],
    f_gate: [f32; HIDDEN_SIZE],
    g_gate: [f32; HIDDEN_SIZE],
    o_gate: [f32; HIDDEN_SIZE],
    c_tanh: [f32; HIDDEN_SIZE],
}

impl StepCache {
    fn new() -> Self {
        Self {
            h_prev: [0.0_f32; HIDDEN_SIZE],
            c_prev: [0.0_f32; HIDDEN_SIZE],
            i_gate: [0.0_f32; HIDDEN_SIZE],
            f_gate: [0.0_f32; HIDDEN_SIZE],
            g_gate: [0.0_f32; HIDDEN_SIZE],
            o_gate: [0.0_f32; HIDDEN_SIZE],
            c_tanh: [0.0_f32; HIDDEN_SIZE],
        }
    }
}

pub(super) struct ForwardCache {
    steps: Vec<StepCache>,
    active_steps: usize,
    dropout_mask: [f32; HIDDEN_SIZE],
    dropped_h: [f32; HIDDEN_SIZE],
    pub(super) y_hat: [f32; NUM_BALLS],
}

impl ForwardCache {
    pub(super) fn with_capacity(seq_len: usize) -> Self {
        Self {
            steps: Vec::with_capacity(seq_len),
            active_steps: 0,
            dropout_mask: [1.0_f32; HIDDEN_SIZE],
            dropped_h: [0.0_f32; HIDDEN_SIZE],
            y_hat: [0.0_f32; NUM_BALLS],
        }
    }
}

pub(super) struct LottoLstmModel {
    input_size: usize,
    gate_i: GateParams,
    gate_f: GateParams,
    gate_g: GateParams,
    gate_o: GateParams,
    dense_w: ParamTensor,
    dense_b: ParamTensor,
    dropout_rate: f32,
    adam_step_count: u32,
}

impl LottoLstmModel {
    pub(super) fn new(input_size: usize, dropout_rate: f32, rng: &mut impl Rng) -> Self {
        Self {
            input_size,
            gate_i: GateParams::new(input_size, HIDDEN_SIZE, 0.0, rng),
            gate_f: GateParams::new(input_size, HIDDEN_SIZE, 1.0, rng),
            gate_g: GateParams::new(input_size, HIDDEN_SIZE, 0.0, rng),
            gate_o: GateParams::new(input_size, HIDDEN_SIZE, 0.0, rng),
            dense_w: ParamTensor::glorot_uniform(HIDDEN_SIZE, NUM_BALLS, rng),
            dense_b: ParamTensor::zeros(NUM_BALLS),
            dropout_rate,
            adam_step_count: 0,
        }
    }

    fn gate_refs(&self) -> [&GateParams; 4] {
        // 배열 순서는 input, forget, candidate, output 게이트다.
        [&self.gate_i, &self.gate_f, &self.gate_g, &self.gate_o]
    }

    fn gate_refs_mut(&mut self) -> [&mut GateParams; 4] {
        [
            &mut self.gate_i,
            &mut self.gate_f,
            &mut self.gate_g,
            &mut self.gate_o,
        ]
    }

    pub(super) fn summary(&self, seq_len: usize) {
        let lstm_params = self
            .gate_refs()
            .iter()
            .map(|gate| gate.param_count())
            .sum::<usize>();
        let dense_params = self.dense_w.data.len() + self.dense_b.data.len();
        let total = lstm_params + dense_params;
        let input_shape = format!("(None, {seq_len}, {})", self.input_size);

        println!("Model: \"Lotto_LSTM_Model\"");
        println!("┏━━━━━━━━━━━━━━━━━━━━━━┳━━━━━━━━━━━━━━━━━━━━┳━━━━━━━━━━━━━━┓");
        println!("┃ Layer (type)         ┃ Output Shape       ┃      Param # ┃");
        println!("┡━━━━━━━━━━━━━━━━━━━━━━╇━━━━━━━━━━━━━━━━━━━━╇━━━━━━━━━━━━━━┩");
        println!("│ Input_Layer (Input)  │ {input_shape:<18} │            0 │");
        println!("│ LSTM_Layer (LSTM)    │ (None, {HIDDEN_SIZE:<3})        │ {lstm_params:>12} │");
        println!("│ Dropout_Layer        │ (None, {HIDDEN_SIZE:<3})        │            0 │");
        println!("│ Output_Layer (Dense) │ (None, {NUM_BALLS})         │ {dense_params:>12} │");
        println!("└──────────────────────┴────────────────────┴──────────────┘");
        println!(" Total params: {total} (trainable: {total})");
    }

    pub(super) fn zero_grad(&mut self) {
        for gate in self.gate_refs_mut() {
            gate.zero_grad();
        }
        self.dense_w.zero_grad();
        self.dense_b.zero_grad();
    }

    pub(super) fn adam_step(&mut self, lr: f32, weight_decay: f32) {
        self.adam_step_count += 1;
        let step = self.adam_step_count;
        let beta1 = 0.9_f32;
        let beta2 = 0.999_f32;
        let eps = 1e-7_f32;

        for gate in self.gate_refs_mut() {
            gate.adam_step(lr, beta1, beta2, eps, weight_decay, step);
        }
        self.dense_w
            .adam_step(lr, beta1, beta2, eps, weight_decay, step);
        self.dense_b.adam_step(lr, beta1, beta2, eps, 0.0, step);
    }

    pub(super) fn snapshot(&self) -> ModelWeights {
        ModelWeights {
            gates: self.gate_refs().map(GateParams::snapshot),
            dense_w: self.dense_w.snapshot(),
            dense_b: self.dense_b.snapshot(),
        }
    }

    pub(super) fn restore(&mut self, snap: &ModelWeights) {
        for (gate, gate_snapshot) in self.gate_refs_mut().into_iter().zip(&snap.gates) {
            gate.restore(gate_snapshot);
        }
        self.dense_w.restore(&snap.dense_w);
        self.dense_b.restore(&snap.dense_b);
    }

    pub(super) fn clip_gradients(&mut self, max_norm: f32) -> f32 {
        let mut sq_sum = 0.0_f64;
        for gate in self.gate_refs() {
            for &g in gate
                .w
                .grad
                .iter()
                .chain(gate.u.grad.iter())
                .chain(gate.b.grad.iter())
            {
                sq_sum += (g as f64) * (g as f64);
            }
        }
        for &g in self.dense_w.grad.iter().chain(self.dense_b.grad.iter()) {
            sq_sum += (g as f64) * (g as f64);
        }

        let norm = sq_sum.sqrt() as f32;
        if max_norm > 0.0 && norm.is_finite() && norm > max_norm {
            let scale = max_norm / norm;
            for gate in self.gate_refs_mut() {
                for g in gate
                    .w
                    .grad
                    .iter_mut()
                    .chain(gate.u.grad.iter_mut())
                    .chain(gate.b.grad.iter_mut())
                {
                    *g *= scale;
                }
            }
            for g in self
                .dense_w
                .grad
                .iter_mut()
                .chain(self.dense_b.grad.iter_mut())
            {
                *g *= scale;
            }
        }
        norm
    }

    // 각 시점의 LSTM 게이트와 최종 은닉 상태를 계산하고 출력 번호별 확률을 만든다.
    pub(super) fn forward_into<R: Rng + ?Sized>(
        &self,
        cache: &mut ForwardCache,
        x_seq: &[Vec<f32>],
        rng: Option<&mut R>,
    ) {
        let mut h_prev = [0.0_f32; HIDDEN_SIZE];
        let mut c_prev = [0.0_f32; HIDDEN_SIZE];
        let gates = self.gate_refs();
        cache.active_steps = x_seq.len();

        for (t, x) in x_seq.iter().enumerate() {
            if cache.steps.len() <= t {
                cache.steps.push(StepCache::new());
            }
            let step = &mut cache.steps[t];
            step.h_prev = h_prev;
            step.c_prev = c_prev;

            let mut h_curr = [0.0_f32; HIDDEN_SIZE];
            let mut c_curr = [0.0_f32; HIDDEN_SIZE];

            for u in 0..HIDDEN_SIZE {
                let w_row = u * self.input_size;
                // 네 게이트의 합을 같은 입력·은닉 상태 순회에서 누적한다.
                let mut sums = gates.map(|gate| gate.b.data[u]);

                for (j, &xj) in x.iter().enumerate() {
                    if xj != 0.0 {
                        for (gate, sum) in gates.iter().zip(sums.iter_mut()) {
                            *sum += gate.w.data[w_row + j] * xj;
                        }
                    }
                }

                if t > 0 {
                    let u_row = u * HIDDEN_SIZE;
                    for (hj, &hp) in h_prev.iter().enumerate() {
                        for (gate, sum) in gates.iter().zip(sums.iter_mut()) {
                            *sum += gate.u.data[u_row + hj] * hp;
                        }
                    }
                }

                let iv = sigmoid(sums[0]);
                let fv = sigmoid(sums[1]);
                let gv = sums[2].tanh();
                let ov = sigmoid(sums[3]);
                let c = fv * c_prev[u] + iv * gv;
                let ct = c.tanh();

                step.i_gate[u] = iv;
                step.f_gate[u] = fv;
                step.g_gate[u] = gv;
                step.o_gate[u] = ov;
                step.c_tanh[u] = ct;
                c_curr[u] = c;
                h_curr[u] = ov * ct;
            }

            h_prev = h_curr;
            c_prev = c_curr;
        }

        cache.dropout_mask.fill(1.0);
        cache.dropped_h = h_prev;
        if let Some(rng) = rng
            && self.dropout_rate > 0.0
        {
            let keep_prob = 1.0 - self.dropout_rate;
            let scale = 1.0 / keep_prob;
            for (u, (mask, dh)) in cache
                .dropout_mask
                .iter_mut()
                .zip(cache.dropped_h.iter_mut())
                .enumerate()
            {
                if rng.r#gen::<f32>() < keep_prob {
                    *mask = scale;
                    *dh = h_prev[u] * scale;
                } else {
                    *mask = 0.0;
                    *dh = 0.0;
                }
            }
        }

        for (k, out) in cache.y_hat.iter_mut().enumerate() {
            let row = k * HIDDEN_SIZE;
            let dot: f32 = self.dense_w.data[row..row + HIDDEN_SIZE]
                .iter()
                .zip(cache.dropped_h.iter())
                .map(|(w, d)| w * d)
                .sum();
            *out = sigmoid(dot + self.dense_b.data[k]);
        }
    }

    fn forward<R: Rng + ?Sized>(&self, x_seq: &[Vec<f32>], rng: Option<&mut R>) -> ForwardCache {
        let mut cache = ForwardCache::with_capacity(x_seq.len());
        self.forward_into(&mut cache, x_seq, rng);
        cache
    }

    // 출력 BCE 기울기를 시간 역순으로 전파해 Dense와 네 LSTM 게이트의 기울기를 누적한다.
    pub(super) fn backward(
        &mut self,
        cache: &ForwardCache,
        x_seq: &[Vec<f32>],
        target: &[f32; NUM_BALLS],
        batch_scale: f32,
    ) {
        let mut dz = [0.0_f32; NUM_BALLS];
        for k in 0..NUM_BALLS {
            dz[k] = (cache.y_hat[k] - target[k]) * batch_scale;
            self.dense_b.grad[k] += dz[k];
        }

        let mut dd = [0.0_f32; HIDDEN_SIZE];
        for (k, &dzk) in dz.iter().enumerate() {
            let row = k * HIDDEN_SIZE;
            for u in 0..HIDDEN_SIZE {
                self.dense_w.grad[row + u] += dzk * cache.dropped_h[u];
                dd[u] += self.dense_w.data[row + u] * dzk;
            }
        }

        let mut dh_next = [0.0_f32; HIDDEN_SIZE];
        for u in 0..HIDDEN_SIZE {
            dh_next[u] = dd[u] * cache.dropout_mask[u];
        }
        let mut dc_next = [0.0_f32; HIDDEN_SIZE];
        let input_size = self.input_size;
        let mut gates = self.gate_refs_mut();

        for (t, (step, x)) in cache.steps[..cache.active_steps]
            .iter()
            .zip(x_seq.iter())
            .enumerate()
            .rev()
        {
            let mut dh_prev = [0.0_f32; HIDDEN_SIZE];
            let mut dc_prev = [0.0_f32; HIDDEN_SIZE];

            for u in 0..HIDDEN_SIZE {
                let dh = dh_next[u];
                let ct = step.c_tanh[u];
                let iv = step.i_gate[u];
                let fv = step.f_gate[u];
                let gv = step.g_gate[u];
                let ov = step.o_gate[u];

                let da_o = dh * ct * ov * (1.0 - ov);
                let dc = dc_next[u] + dh * ov * (1.0 - ct * ct);
                let da_i = dc * gv * iv * (1.0 - iv);
                let da_g = dc * iv * (1.0 - gv * gv);
                let da_f = dc * step.c_prev[u] * fv * (1.0 - fv);
                // 편미분 배열 순서는 gate_refs와 맞춰야 한다.
                let gate_deltas = [da_i, da_f, da_g, da_o];

                for (gate, &delta) in gates.iter_mut().zip(&gate_deltas) {
                    gate.b.grad[u] += delta;
                }

                let w_row = u * input_size;
                for (j, &xj) in x.iter().enumerate() {
                    if xj != 0.0 {
                        for (gate, &delta) in gates.iter_mut().zip(&gate_deltas) {
                            gate.w.grad[w_row + j] += delta * xj;
                        }
                    }
                }

                if t > 0 {
                    let u_row = u * HIDDEN_SIZE;
                    dc_prev[u] = dc * fv;
                    for hj in 0..HIDDEN_SIZE {
                        let hp = step.h_prev[hj];
                        for (gate, &delta) in gates.iter_mut().zip(&gate_deltas) {
                            gate.u.grad[u_row + hj] += delta * hp;
                        }
                        dh_prev[hj] += gates
                            .iter()
                            .zip(gate_deltas)
                            .map(|(gate, delta)| gate.u.data[u_row + hj] * delta)
                            .sum::<f32>();
                    }
                }
            }

            dh_next = dh_prev;
            dc_next = dc_prev;
        }
    }

    pub(super) fn predict(&self, x_seq: &[Vec<f32>]) -> [f32; NUM_BALLS] {
        self.forward::<StdRng>(x_seq, None).y_hat
    }

    pub(super) fn evaluate(
        &self,
        encoded_rows: &[Vec<f32>],
        starts: &[usize],
        seq_len: usize,
        ys: &[[f32; NUM_BALLS]],
    ) -> (f32, f32) {
        if starts.is_empty() {
            return (0.0, 0.0);
        }
        let mut cache = ForwardCache::with_capacity(seq_len);
        let mut total_loss = 0.0_f64;
        let mut total_hits = 0_usize;
        let total_elems = starts.len() * NUM_BALLS;

        for (&start, y) in starts.iter().zip(ys.iter()) {
            let x_seq = &encoded_rows[start..start + seq_len];
            self.forward_into::<StdRng>(&mut cache, x_seq, None);
            let (loss, hits) = bce_and_hits(&cache.y_hat, y);
            total_loss += loss;
            total_hits += hits;
        }

        (
            (total_loss / total_elems as f64) as f32,
            total_hits as f32 / (starts.len() * DRAW_COUNT) as f32,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;

    fn sample_batch() -> (Vec<Vec<f32>>, [f32; NUM_BALLS]) {
        let mut x_seq = vec![vec![0.0_f32; NUM_BALLS]; 2];
        x_seq[0][0] = 1.0;
        x_seq[0][7] = 1.0;
        x_seq[1][3] = 1.0;
        x_seq[1][11] = 1.0;
        let mut y = [0.0_f32; NUM_BALLS];
        y[3] = 1.0;
        y[11] = 1.0;
        (x_seq, y)
    }

    #[test]
    fn forward_and_backward_are_finite() {
        let mut rng = StdRng::seed_from_u64(7);
        let mut model = LottoLstmModel::new(NUM_BALLS, 0.2, &mut rng);
        let (x_seq, y) = sample_batch();
        let cache = model.forward::<StdRng>(&x_seq, Some(&mut rng));
        assert!(cache
            .y_hat
            .iter()
            .all(|p| p.is_finite() && (0.0..=1.0).contains(p)));

        model.zero_grad();
        model.backward(&cache, &x_seq, &y, 1.0);
        assert!(model.dense_w.grad.iter().all(|g| g.is_finite()));
        assert!(model.dense_b.grad.iter().all(|g| g.is_finite()));
        assert!(model.gate_i.w.grad.iter().all(|g| g.is_finite()));
        assert!(model.gate_f.u.grad.iter().all(|g| g.is_finite()));
        assert!(model.gate_g.b.grad.iter().all(|g| g.is_finite()));
        assert!(model.gate_o.w.grad.iter().all(|g| g.is_finite()));
    }

    fn assert_grad_matches_fd(
        model: &mut LottoLstmModel,
        x_seq: &[Vec<f32>],
        y: &[f32; NUM_BALLS],
        param: impl Fn(&mut LottoLstmModel) -> &mut f32,
        analytic: f32,
    ) {
        let eps = 1e-3_f32;
        let original = *param(model);
        *param(model) = original + eps;
        let plus = bce_and_hits(&model.forward::<StdRng>(x_seq, None).y_hat, y).0;
        *param(model) = original - eps;
        let minus = bce_and_hits(&model.forward::<StdRng>(x_seq, None).y_hat, y).0;
        *param(model) = original;
        let numeric = ((plus - minus) / (2.0 * eps as f64)) as f32;
        assert!(
            (analytic - numeric).abs() <= 1e-2 * (1.0 + analytic.abs() + numeric.abs()),
            "gradient mismatch: analytic={analytic}, numeric={numeric}"
        );
    }

    #[test]
    fn bptt_matches_finite_differences() {
        let mut rng = StdRng::seed_from_u64(7);
        let mut model = LottoLstmModel::new(NUM_BALLS, 0.0, &mut rng);
        let (x_seq, y) = sample_batch();
        let cache = model.forward::<StdRng>(&x_seq, None);
        model.zero_grad();
        model.backward(&cache, &x_seq, &y, 1.0);

        let d_idx = 3 * HIDDEN_SIZE + 2;
        let g_dense_w = model.dense_w.grad[d_idx];
        let g_dense_b = model.dense_b.grad[3];
        let g_gate_w = model.gate_i.w.grad[0];
        let g_gate_u = model.gate_o.u.grad[0];
        let g_gate_b = model.gate_f.b.grad[0];

        assert_grad_matches_fd(&mut model, &x_seq, &y, |m| &mut m.dense_w.data[d_idx], g_dense_w);
        assert_grad_matches_fd(&mut model, &x_seq, &y, |m| &mut m.dense_b.data[3], g_dense_b);
        assert_grad_matches_fd(&mut model, &x_seq, &y, |m| &mut m.gate_i.w.data[0], g_gate_w);
        assert_grad_matches_fd(&mut model, &x_seq, &y, |m| &mut m.gate_o.u.data[0], g_gate_u);
        assert_grad_matches_fd(&mut model, &x_seq, &y, |m| &mut m.gate_f.b.data[0], g_gate_b);
    }
}
