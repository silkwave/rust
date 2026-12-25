use std::env;
use std::error::Error;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use rand::Rng;
use rand::seq::SliceRandom;

// =====================================================================
// 모델 및 학습 하이퍼파라미터 상수
// =====================================================================
const NUM_BALLS: usize = 45;
const HIDDEN_SIZE: usize = 128;
const DRAW_COUNT: usize = 6;
const DEFAULT_CSV_PATH: &str = "./lotto.csv";
const HISTORY_SVG_PATH: &str = "./training_history.svg";
const DEFAULT_VAL_RATIO: f64 = 0.15;
const DROPOUT_RATE: f32 = 0.2;
const LEARNING_RATE: f32 = 0.001;
const EPOCHS: usize = 100;
const BATCH_SIZE: usize = 16;
const PATIENCE: usize = 20;

// =====================================================================
// 1. 데이터 전처리 및 시계열 데이터셋 구축
// =====================================================================
#[derive(Debug, Clone)]
struct LottoRow {
    round: u32,
    numbers: [u8; DRAW_COUNT],
}

#[derive(Debug, Clone)]
struct Dataset {
    x_train: Vec<[f32; NUM_BALLS]>,
    y_train: Vec<[f32; NUM_BALLS]>,
    x_val: Vec<[f32; NUM_BALLS]>,
    y_val: Vec<[f32; NUM_BALLS]>,
    rows: Vec<LottoRow>,
}

/// 로또 당첨 번호 6개(1~45)를 45차원 멀티-핫(Multi-hot) 벡터로 변환한다.
fn numbers_to_ohbin(numbers: &[u8]) -> [f32; NUM_BALLS] {
    let mut ohbin = [0.0_f32; NUM_BALLS];
    for &number in numbers {
        if (1..=NUM_BALLS as u8).contains(&number) {
            ohbin[(number - 1) as usize] = 1.0;
        }
    }
    ohbin
}

/// 45차원 멀티-핫(또는 확률) 벡터를 임계값 0.5 이상의 오름차순 번호 리스트로 역변환한다.
#[allow(dead_code)]
fn ohbin_to_numbers(ohbin: &[f32; NUM_BALLS]) -> Vec<usize> {
    ohbin
        .iter()
        .enumerate()
        .filter_map(|(idx, &val)| (val >= 0.5).then_some(idx + 1))
        .collect()
}

/// CSV 파일에서 로또 당첨 이력을 읽고 (헤더 행이 있으면 자동 건너뜀) 시계열 순서를 보존하여 분할한다.
fn prepare_dataset(file_path: &str, val_ratio: f64) -> Result<Dataset, Box<dyn Error>> {
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .from_path(file_path)?;

    let mut rows = Vec::new();
    let mut col_count = 0_usize;

    for result in reader.records() {
        let record = result?;
        if record.len() < 7 {
            continue;
        }

        // 헤더 행("회차,...")은 숫자 파싱이 실패하므로 자동으로 건너뛴다.
        let Ok(round) = record[0].trim().parse::<u32>() else {
            continue;
        };

        let parsed_numbers: Option<Vec<u8>> = (1..=DRAW_COUNT)
            .map(|i| record[i].trim().parse::<u8>().ok())
            .collect();

        let Some(nums) = parsed_numbers else {
            continue;
        };

        if let Ok(numbers) = <[u8; DRAW_COUNT]>::try_from(nums) {
            col_count = col_count.max(record.len());
            rows.push(LottoRow { round, numbers });
        }
    }

    if rows.len() < 2 {
        return Err(format!(
            "시계열 학습을 위해 최소 2개 회차 이상의 데이터가 필요합니다 (로드된 회차: {}개).",
            rows.len()
        )
        .into());
    }

    println!(
        "[데이터 로드] 총 {}개 회차의 데이터가 로드되었습니다. (컬럼 수: {col_count})",
        rows.len()
    );

    // X: 0..N-1 회차 멀티-핫 벡터, y: 1..N 회차 멀티-핫 벡터
    let x_all: Vec<[f32; NUM_BALLS]> = rows[..rows.len() - 1]
        .iter()
        .map(|r| numbers_to_ohbin(&r.numbers))
        .collect();
    let y_all: Vec<[f32; NUM_BALLS]> = rows[1..]
        .iter()
        .map(|r| numbers_to_ohbin(&r.numbers))
        .collect();

    // 시계열 순서 보존 분할 (무작위 셔플 없음)
    let split_idx = (((x_all.len() as f64) * (1.0 - val_ratio)) as usize).max(1);
    let x_train = x_all[..split_idx].to_vec();
    let y_train = y_all[..split_idx].to_vec();
    let x_val = x_all[split_idx..].to_vec();
    let y_val = y_all[split_idx..].to_vec();

    println!(
        "[데이터 분할] 훈련 데이터(Train): {}개 | 검증 데이터(Val): {}개",
        x_train.len(),
        x_val.len()
    );
    println!(
        "              입력 X 형상: ({}, 1, {NUM_BALLS}) | 출력 y 형상: ({}, {NUM_BALLS})",
        x_all.len(),
        y_all.len()
    );

    Ok(Dataset {
        x_train,
        y_train,
        x_val,
        y_val,
        rows,
    })
}

// =====================================================================
// 2. 수학 유틸리티 및 Adam 옵티마이저 텐서
// =====================================================================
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
    fn zeros(len: usize) -> Self {
        Self {
            data: vec![0.0; len],
            grad: vec![0.0; len],
            m: vec![0.0; len],
            v: vec![0.0; len],
        }
    }

    /// Keras 기본 커널 초기화(Glorot Uniform)
    fn glorot_uniform(fan_in: usize, fan_out: usize, rng: &mut impl Rng) -> Self {
        let limit = (6.0_f32 / (fan_in + fan_out) as f32).sqrt();
        let data = (0..(fan_in * fan_out))
            .map(|_| rng.gen_range(-limit..=limit))
            .collect();
        let len = fan_in * fan_out;
        Self {
            data,
            grad: vec![0.0; len],
            m: vec![0.0; len],
            v: vec![0.0; len],
        }
    }

    fn zero_grad(&mut self) {
        self.grad.fill(0.0);
    }

    fn adam_step(&mut self, lr: f32, beta1: f32, beta2: f32, eps: f32, step: u32) {
        let bias_corr1 = 1.0 - beta1.powi(step as i32);
        let bias_corr2 = 1.0 - beta2.powi(step as i32);

        for (((w, g), m), v) in self
            .data
            .iter_mut()
            .zip(self.grad.iter())
            .zip(self.m.iter_mut())
            .zip(self.v.iter_mut())
        {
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

/// LSTM 4개 게이트(i, f, g, o) 가중치 묶음
struct GateParams {
    w: ParamTensor, // (hidden_size, input_size)
    u: ParamTensor, // (hidden_size, hidden_size)
    b: ParamTensor, // (hidden_size)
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

    fn adam_step(&mut self, lr: f32, beta1: f32, beta2: f32, eps: f32, step: u32) {
        self.w.adam_step(lr, beta1, beta2, eps, step);
        self.u.adam_step(lr, beta1, beta2, eps, step);
        self.b.adam_step(lr, beta1, beta2, eps, step);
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

type GateSnapshot = (Vec<f32>, Vec<f32>, Vec<f32>);

struct ModelWeights {
    gate_i: GateSnapshot,
    gate_f: GateSnapshot,
    gate_g: GateSnapshot,
    gate_o: GateSnapshot,
    dense_w: Vec<f32>,
    dense_b: Vec<f32>,
}

// =====================================================================
// 3. LSTM(128) + Dropout(0.2) + Dense(45, Sigmoid) 모델 구현
// =====================================================================
struct ForwardCache {
    x: [f32; NUM_BALLS],
    i_gate: [f32; HIDDEN_SIZE],
    f_gate: [f32; HIDDEN_SIZE],
    g_gate: [f32; HIDDEN_SIZE],
    o_gate: [f32; HIDDEN_SIZE],
    c_tanh: [f32; HIDDEN_SIZE],
    dropout_mask: [f32; HIDDEN_SIZE],
    dropped_h: [f32; HIDDEN_SIZE],
    y_hat: [f32; NUM_BALLS],
}

struct LottoLstmModel {
    gate_i: GateParams,
    gate_f: GateParams,
    gate_g: GateParams,
    gate_o: GateParams,
    dense_w: ParamTensor, // (NUM_BALLS, HIDDEN_SIZE)
    dense_b: ParamTensor, // (NUM_BALLS)
    dropout_rate: f32,
    adam_step_count: u32,
}

impl LottoLstmModel {
    fn new(dropout_rate: f32, rng: &mut impl Rng) -> Self {
        // Keras 기본값과 동일하게 forget gate bias는 1.0(unit_forget_bias=True)으로 초기화
        Self {
            gate_i: GateParams::new(NUM_BALLS, HIDDEN_SIZE, 0.0, rng),
            gate_f: GateParams::new(NUM_BALLS, HIDDEN_SIZE, 1.0, rng),
            gate_g: GateParams::new(NUM_BALLS, HIDDEN_SIZE, 0.0, rng),
            gate_o: GateParams::new(NUM_BALLS, HIDDEN_SIZE, 0.0, rng),
            dense_w: ParamTensor::glorot_uniform(HIDDEN_SIZE, NUM_BALLS, rng),
            dense_b: ParamTensor::zeros(NUM_BALLS),
            dropout_rate,
            adam_step_count: 0,
        }
    }

    fn summary(&self) {
        let lstm_params = self.gate_i.param_count()
            + self.gate_f.param_count()
            + self.gate_g.param_count()
            + self.gate_o.param_count();
        let dense_params = self.dense_w.data.len() + self.dense_b.data.len();
        let total = lstm_params + dense_params;

        println!("Model: \"Lotto_LSTM_Model\"");
        println!("┏━━━━━━━━━━━━━━━━━━━━━━┳━━━━━━━━━━━━━━━━━━━━┳━━━━━━━━━━━━━━┓");
        println!("┃ Layer (type)         ┃ Output Shape       ┃      Param # ┃");
        println!("┡━━━━━━━━━━━━━━━━━━━━━━╇━━━━━━━━━━━━━━━━━━━━╇━━━━━━━━━━━━━━┩");
        println!("│ Input_Layer (Input)  │ (None, 1, {NUM_BALLS})      │            0 │");
        println!("│ LSTM_Layer (LSTM)    │ (None, {HIDDEN_SIZE})        │ {lstm_params:>12} │");
        println!("│ Dropout_Layer        │ (None, {HIDDEN_SIZE})        │            0 │");
        println!("│ Output_Layer (Dense) │ (None, {NUM_BALLS})         │ {dense_params:>12} │");
        println!("└──────────────────────┴────────────────────┴──────────────┘");
        println!(" Total params: {total} (trainable: {total})");
    }

    fn zero_grad(&mut self) {
        self.gate_i.zero_grad();
        self.gate_f.zero_grad();
        self.gate_g.zero_grad();
        self.gate_o.zero_grad();
        self.dense_w.zero_grad();
        self.dense_b.zero_grad();
    }

    fn adam_step(&mut self, lr: f32) {
        self.adam_step_count += 1;
        let step = self.adam_step_count;
        let beta1 = 0.9_f32;
        let beta2 = 0.999_f32;
        let eps = 1e-7_f32;

        self.gate_i.adam_step(lr, beta1, beta2, eps, step);
        self.gate_f.adam_step(lr, beta1, beta2, eps, step);
        self.gate_g.adam_step(lr, beta1, beta2, eps, step);
        self.gate_o.adam_step(lr, beta1, beta2, eps, step);
        self.dense_w.adam_step(lr, beta1, beta2, eps, step);
        self.dense_b.adam_step(lr, beta1, beta2, eps, step);
    }

    fn snapshot(&self) -> ModelWeights {
        ModelWeights {
            gate_i: self.gate_i.snapshot(),
            gate_f: self.gate_f.snapshot(),
            gate_g: self.gate_g.snapshot(),
            gate_o: self.gate_o.snapshot(),
            dense_w: self.dense_w.snapshot(),
            dense_b: self.dense_b.snapshot(),
        }
    }

    fn restore(&mut self, snap: &ModelWeights) {
        self.gate_i.restore(&snap.gate_i);
        self.gate_f.restore(&snap.gate_f);
        self.gate_g.restore(&snap.gate_g);
        self.gate_o.restore(&snap.gate_o);
        self.dense_w.restore(&snap.dense_w);
        self.dense_b.restore(&snap.dense_b);
    }

    /// 단일 샘플 순전파 (타임스텝 = 1, 초기 상태 h_prev = 0, c_prev = 0)
    fn forward(&self, x: &[f32; NUM_BALLS], training: bool, rng: &mut impl Rng) -> ForwardCache {
        let mut i_gate = [0.0_f32; HIDDEN_SIZE];
        let mut f_gate = [0.0_f32; HIDDEN_SIZE];
        let mut g_gate = [0.0_f32; HIDDEN_SIZE];
        let mut o_gate = [0.0_f32; HIDDEN_SIZE];
        let mut c_tanh = [0.0_f32; HIDDEN_SIZE];
        let mut h = [0.0_f32; HIDDEN_SIZE];

        for u in 0..HIDDEN_SIZE {
            let row = u * NUM_BALLS;
            let mut sum_i = self.gate_i.b.data[u];
            let mut sum_f = self.gate_f.b.data[u];
            let mut sum_g = self.gate_g.b.data[u];
            let mut sum_o = self.gate_o.b.data[u];

            for (j, &xj) in x.iter().enumerate() {
                if xj != 0.0 {
                    sum_i += self.gate_i.w.data[row + j] * xj;
                    sum_f += self.gate_f.w.data[row + j] * xj;
                    sum_g += self.gate_g.w.data[row + j] * xj;
                    sum_o += self.gate_o.w.data[row + j] * xj;
                }
            }

            let iv = sigmoid(sum_i);
            let fv = sigmoid(sum_f);
            let gv = sum_g.tanh();
            let ov = sigmoid(sum_o);
            let c = iv * gv; // c_prev = 0
            let ct = c.tanh();

            i_gate[u] = iv;
            f_gate[u] = fv;
            g_gate[u] = gv;
            o_gate[u] = ov;
            c_tanh[u] = ct;
            h[u] = ov * ct;
        }

        // Inverted Dropout (훈련 시에만 적용)
        let mut dropout_mask = [1.0_f32; HIDDEN_SIZE];
        let mut dropped_h = h;
        if training && self.dropout_rate > 0.0 {
            let keep_prob = 1.0 - self.dropout_rate;
            let scale = 1.0 / keep_prob;
            for (u, (mask, dh)) in dropout_mask
                .iter_mut()
                .zip(dropped_h.iter_mut())
                .enumerate()
            {
                if rng.r#gen::<f32>() < keep_prob {
                    *mask = scale;
                    *dh = h[u] * scale;
                } else {
                    *mask = 0.0;
                    *dh = 0.0;
                }
            }
        }

        // Dense(45, sigmoid)
        let mut y_hat = [0.0_f32; NUM_BALLS];
        for (k, out) in y_hat.iter_mut().enumerate() {
            let row = k * HIDDEN_SIZE;
            let dot: f32 = self.dense_w.data[row..row + HIDDEN_SIZE]
                .iter()
                .zip(dropped_h.iter())
                .map(|(w, d)| w * d)
                .sum();
            *out = sigmoid(dot + self.dense_b.data[k]);
        }

        ForwardCache {
            x: *x,
            i_gate,
            f_gate,
            g_gate,
            o_gate,
            c_tanh,
            dropout_mask,
            dropped_h,
            y_hat,
        }
    }

    /// 단일 샘플 역전파 및 배치 기울기 누적
    fn backward(&mut self, cache: &ForwardCache, target: &[f32; NUM_BALLS], batch_scale: f32) {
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

        for u in 0..HIDDEN_SIZE {
            let dh = dd[u] * cache.dropout_mask[u];
            let ct = cache.c_tanh[u];
            let iv = cache.i_gate[u];
            let fv = cache.f_gate[u];
            let gv = cache.g_gate[u];
            let ov = cache.o_gate[u];

            let da_o = dh * ct * ov * (1.0 - ov);
            let dc = dh * ov * (1.0 - ct * ct);
            let da_i = dc * gv * iv * (1.0 - iv);
            let da_g = dc * iv * (1.0 - gv * gv);
            // c_prev = 0 이므로 df = dc * c_prev = 0
            let da_f = 0.0 * fv * (1.0 - fv);

            self.gate_i.b.grad[u] += da_i;
            self.gate_f.b.grad[u] += da_f;
            self.gate_g.b.grad[u] += da_g;
            self.gate_o.b.grad[u] += da_o;

            let row = u * NUM_BALLS;
            for (j, &xj) in cache.x.iter().enumerate() {
                if xj != 0.0 {
                    self.gate_i.w.grad[row + j] += da_i * xj;
                    self.gate_f.w.grad[row + j] += da_f * xj;
                    self.gate_g.w.grad[row + j] += da_g * xj;
                    self.gate_o.w.grad[row + j] += da_o * xj;
                }
            }
        }
    }

    /// 단일 입력 샘플의 다음 회차 45개 출현 확률을 추론한다.
    fn predict(&self, x: &[f32; NUM_BALLS]) -> [f32; NUM_BALLS] {
        let mut dummy_rng = rand::thread_rng();
        self.forward(x, false, &mut dummy_rng).y_hat
    }

    /// 주어진 데이터셋에 대한 평균 이진 교차 엔트로피 손실과 이진 정확도를 계산한다.
    fn evaluate(&self, xs: &[[f32; NUM_BALLS]], ys: &[[f32; NUM_BALLS]]) -> (f32, f32) {
        if xs.is_empty() {
            return (0.0, 0.0);
        }
        let mut dummy_rng = rand::thread_rng();
        let mut total_loss = 0.0_f64;
        let mut correct = 0_usize;
        let total_elems = xs.len() * NUM_BALLS;

        for (x, y) in xs.iter().zip(ys.iter()) {
            let y_hat = self.forward(x, false, &mut dummy_rng).y_hat;
            let (loss, hits) = bce_and_hits(&y_hat, y);
            total_loss += loss;
            correct += hits;
        }

        (
            (total_loss / total_elems as f64) as f32,
            correct as f32 / total_elems as f32,
        )
    }
}

fn bce_and_hits(y_hat: &[f32; NUM_BALLS], y: &[f32; NUM_BALLS]) -> (f64, usize) {
    let eps = 1e-7_f64;
    let mut loss_sum = 0.0_f64;
    let mut hits = 0_usize;

    for (&p, &t) in y_hat.iter().zip(y.iter()) {
        let pf = (p as f64).clamp(eps, 1.0 - eps);
        let tf = t as f64;
        loss_sum -= tf * pf.ln() + (1.0 - tf) * (1.0 - pf).ln();

        if (p >= 0.5) == (t >= 0.5) {
            hits += 1;
        }
    }

    (loss_sum, hits)
}

// =====================================================================
// 4. 훈련 루프 및 조기 종료(Early Stopping)
// =====================================================================
struct TrainingHistory {
    train_loss: Vec<f32>,
    val_loss: Vec<f32>,
    train_acc: Vec<f32>,
    val_acc: Vec<f32>,
}

fn fit_model(
    model: &mut LottoLstmModel,
    dataset: &Dataset,
    epochs: usize,
    batch_size: usize,
    patience: usize,
    lr: f32,
    rng: &mut impl Rng,
) -> TrainingHistory {
    let n_train = dataset.x_train.len();
    let has_val = !dataset.x_val.is_empty();
    let mut indices: Vec<usize> = (0..n_train).collect();

    let mut history = TrainingHistory {
        train_loss: Vec::with_capacity(epochs),
        val_loss: Vec::with_capacity(epochs),
        train_acc: Vec::with_capacity(epochs),
        val_acc: Vec::with_capacity(epochs),
    };

    let mut best_val_loss = f32::INFINITY;
    let mut best_epoch = 0_usize;
    let mut best_weights: Option<ModelWeights> = None;
    let mut wait = 0_usize;

    for epoch in 1..=epochs {
        // 훈련 미니배치 순서 셔플 (Train/Val 분할 자체는 시계열 순서 유지)
        indices.shuffle(rng);

        let mut train_loss_sum = 0.0_f64;
        let mut train_correct = 0_usize;

        for batch in indices.chunks(batch_size) {
            model.zero_grad();
            let batch_scale = 1.0 / (batch.len() * NUM_BALLS) as f32;

            for &idx in batch {
                let x = &dataset.x_train[idx];
                let y = &dataset.y_train[idx];
                let cache = model.forward(x, true, rng);
                let (loss, hits) = bce_and_hits(&cache.y_hat, y);
                train_loss_sum += loss;
                train_correct += hits;
                model.backward(&cache, y, batch_scale);
            }

            model.adam_step(lr);
        }

        let total_train_elems = n_train * NUM_BALLS;
        let tr_loss = (train_loss_sum / total_train_elems as f64) as f32;
        let tr_acc = train_correct as f32 / total_train_elems as f32;

        history.train_loss.push(tr_loss);
        history.train_acc.push(tr_acc);

        if has_val {
            let (va_loss, va_acc) = model.evaluate(&dataset.x_val, &dataset.y_val);
            history.val_loss.push(va_loss);
            history.val_acc.push(va_acc);

            println!(
                "Epoch {epoch:>3}/{epochs} - loss: {tr_loss:.4} - binary_accuracy: {tr_acc:.4} - val_loss: {va_loss:.4} - val_binary_accuracy: {va_acc:.4}"
            );

            if va_loss < best_val_loss {
                best_val_loss = va_loss;
                best_epoch = epoch;
                best_weights = Some(model.snapshot());
                wait = 0;
            } else {
                wait += 1;
                if wait >= patience {
                    println!(
                        "Epoch {epoch}: early stopping (최적 val_loss: {best_val_loss:.4} at epoch {best_epoch})"
                    );
                    break;
                }
            }
        } else {
            println!("Epoch {epoch:>3}/{epochs} - loss: {tr_loss:.4} - binary_accuracy: {tr_acc:.4}");
        }
    }

    if let Some(weights) = best_weights {
        println!("Restoring model weights from the end of the best epoch: {best_epoch}.");
        model.restore(&weights);
    }

    history
}

// =====================================================================
// 5. 예측 확률 기반 로또 번호 추첨 알고리즘
// =====================================================================
#[derive(Copy, Clone)]
enum SamplingMethod {
    Weighted,
    TopK,
}

/// 예측 확률 분포에서 중복 없이 `count`개의 로또 번호(1~45)를 오름차순으로 추출한다.
fn sample_numbers_from_probability(
    nums_prob: &[f32; NUM_BALLS],
    count: usize,
    method: SamplingMethod,
    temperature: f64,
    rng: &mut impl Rng,
) -> Vec<usize> {
    let count = count.min(NUM_BALLS);

    if matches!(method, SamplingMethod::TopK) {
        let mut indexed: Vec<(usize, f64)> = nums_prob
            .iter()
            .enumerate()
            .map(|(i, &p)| (i + 1, p as f64))
            .collect();
        indexed.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut selected: Vec<usize> = indexed.into_iter().take(count).map(|(n, _)| n).collect();
        selected.sort_unstable();
        return selected;
    }

    // 수치 안정성 클리핑 및 온도(Temperature) 스케일링
    let temp = temperature.max(1e-5);
    let log_probs: Vec<f64> = nums_prob
        .iter()
        .map(|&p| (p as f64).clamp(1e-7, 1.0).ln() / temp)
        .collect();
    let max_log = log_probs.iter().copied().fold(f64::NEG_INFINITY, f64::max);

    let mut weights: Vec<(usize, f64)> = log_probs
        .into_iter()
        .enumerate()
        .map(|(i, lp)| (i + 1, (lp - max_log).exp()))
        .collect();

    // 비복원 가중치 무작위 추출
    let mut selected = Vec::with_capacity(count);
    for _ in 0..count {
        let total: f64 = weights.iter().map(|(_, w)| *w).sum();
        let mut threshold = rng.gen_range(0.0..total);
        let mut pick_idx = weights.len() - 1;

        for (idx, (_, w)) in weights.iter().enumerate() {
            if threshold < *w {
                pick_idx = idx;
                break;
            }
            threshold -= *w;
        }

        let (num, _) = weights.swap_remove(pick_idx);
        selected.push(num);
    }

    selected.sort_unstable();
    selected
}

// =====================================================================
// 6. 학습 곡선 SVG 시각화 (외부 그래픽/폰트 의존성 없음)
// =====================================================================
fn build_polyline_points(
    values: &[f32],
    x_left: f64,
    plot_w: f64,
    y_top: f64,
    plot_h: f64,
    y_min: f64,
    y_max: f64,
) -> String {
    let denom_x = (values.len().saturating_sub(1)).max(1) as f64;
    let denom_y = (y_max - y_min).max(1e-9);

    values
        .iter()
        .enumerate()
        .map(|(i, &val)| {
            let x = x_left + (i as f64 / denom_x) * plot_w;
            let norm = ((val as f64 - y_min) / denom_y).clamp(0.0, 1.0);
            let y = y_top + plot_h * (1.0 - norm);
            format!("{x:.2},{y:.2}")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[allow(clippy::too_many_arguments)]
fn write_subplot_svg(
    out: &mut impl Write,
    offset_x: f64,
    width: f64,
    height: f64,
    title: &str,
    y_label: &str,
    train_vals: &[f32],
    val_vals: &[f32],
    train_label: &str,
    val_label: &str,
) -> std::io::Result<()> {
    if train_vals.is_empty() {
        return Ok(());
    }

    let pad_l = 74.0;
    let pad_r = 24.0;
    let pad_t = 48.0;
    let pad_b = 58.0;
    let x_left = offset_x + pad_l;
    let y_top = pad_t;
    let plot_w = width - pad_l - pad_r;
    let plot_h = height - pad_t - pad_b;

    let mut min_v = f64::INFINITY;
    let mut max_v = f64::NEG_INFINITY;
    for &v in train_vals.iter().chain(val_vals.iter()) {
        min_v = min_v.min(v as f64);
        max_v = max_v.max(v as f64);
    }
    let margin = ((max_v - min_v) * 0.08).max(0.01);
    let y_min = (min_v - margin).max(0.0);
    let y_max = max_v + margin;

    // 제목 및 축 라벨
    writeln!(
        out,
        "<text x=\"{:.1}\" y=\"26\" text-anchor=\"middle\" font-size=\"15\" font-weight=\"bold\" fill=\"#222\">{title}</text>",
        x_left + plot_w / 2.0
    )?;
    writeln!(
        out,
        "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-size=\"12\" fill=\"#333\">에포크(Epoch)</text>",
        x_left + plot_w / 2.0,
        height - 16.0
    )?;
    writeln!(
        out,
        "<text transform=\"translate({:.1},{:.1}) rotate(-90)\" text-anchor=\"middle\" font-size=\"12\" fill=\"#333\">{y_label}</text>",
        offset_x + 20.0,
        y_top + plot_h / 2.0
    )?;

    // 그리드 및 y축 눈금 (5단계)
    for step in 0..=4 {
        let ratio = step as f64 / 4.0;
        let y = y_top + plot_h * (1.0 - ratio);
        let val = y_min + (y_max - y_min) * ratio;
        writeln!(
            out,
            "<line x1=\"{x_left:.1}\" y1=\"{y:.1}\" x2=\"{:.1}\" y2=\"{y:.1}\" stroke=\"#d0d7de\" stroke-dasharray=\"4,4\"/>",
            x_left + plot_w
        )?;
        writeln!(
            out,
            "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" font-size=\"11\" fill=\"#555\">{val:.3}</text>",
            x_left - 8.0,
            y + 4.0
        )?;
    }

    // x축 눈금 (최대 6개)
    let epochs = train_vals.len();
    let x_ticks = epochs.min(6);
    for tick in 0..x_ticks {
        let epoch_idx = if x_ticks == 1 {
            0
        } else {
            tick * (epochs - 1) / (x_ticks - 1)
        };
        let x = x_left + (epoch_idx as f64 / (epochs.saturating_sub(1)).max(1) as f64) * plot_w;
        writeln!(
            out,
            "<line x1=\"{x:.1}\" y1=\"{y_top:.1}\" x2=\"{x:.1}\" y2=\"{:.1}\" stroke=\"#eef1f4\" stroke-dasharray=\"4,4\"/>",
            y_top + plot_h
        )?;
        writeln!(
            out,
            "<text x=\"{x:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-size=\"11\" fill=\"#555\">{}</text>",
            y_top + plot_h + 18.0,
            epoch_idx + 1
        )?;
    }

    // 테두리
    writeln!(
        out,
        "<rect x=\"{x_left:.1}\" y=\"{y_top:.1}\" width=\"{plot_w:.1}\" height=\"{plot_h:.1}\" fill=\"none\" stroke=\"#444\" stroke-width=\"1.2\"/>"
    )?;

    // 데이터 선
    let train_pts = build_polyline_points(train_vals, x_left, plot_w, y_top, plot_h, y_min, y_max);
    writeln!(
        out,
        "<polyline fill=\"none\" stroke=\"#1d4ed8\" stroke-width=\"2\" points=\"{train_pts}\"/>"
    )?;

    if !val_vals.is_empty() {
        let val_pts = build_polyline_points(val_vals, x_left, plot_w, y_top, plot_h, y_min, y_max);
        writeln!(
            out,
            "<polyline fill=\"none\" stroke=\"#dc2626\" stroke-width=\"2\" stroke-dasharray=\"6,4\" points=\"{val_pts}\"/>"
        )?;
    }

    // 범례
    let lx = x_left + plot_w - 190.0;
    let ly = y_top + 14.0;
    let lh = if val_vals.is_empty() { 26.0 } else { 46.0 };
    writeln!(
        out,
        "<rect x=\"{lx:.1}\" y=\"{ly:.1}\" width=\"180\" height=\"{lh:.1}\" fill=\"white\" fill-opacity=\"0.9\" stroke=\"#ccc\" rx=\"4\"/>"
    )?;
    writeln!(
        out,
        "<line x1=\"{:.1}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"#1d4ed8\" stroke-width=\"2\"/>",
        lx + 10.0,
        ly + 14.0,
        lx + 34.0,
        ly + 14.0
    )?;
    writeln!(
        out,
        "<text x=\"{:.1}\" y=\"{:.1}\" font-size=\"11\" fill=\"#222\">{train_label}</text>",
        lx + 40.0,
        ly + 18.0
    )?;
    if !val_vals.is_empty() {
        writeln!(
            out,
            "<line x1=\"{:.1}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"#dc2626\" stroke-width=\"2\" stroke-dasharray=\"5,3\"/>",
            lx + 10.0,
            ly + 32.0,
            lx + 34.0,
            ly + 32.0
        )?;
        writeln!(
            out,
            "<text x=\"{:.1}\" y=\"{:.1}\" font-size=\"11\" fill=\"#222\">{val_label}</text>",
            lx + 40.0,
            ly + 36.0
        )?;
    }

    Ok(())
}

fn plot_history(history: &TrainingHistory, output_path: &str) -> std::io::Result<()> {
    let total_w = 1280.0;
    let panel_w = 640.0;
    let total_h = 460.0;

    let file = File::create(output_path)?;
    let mut out = BufWriter::new(file);

    writeln!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{total_w}\" height=\"{total_h}\" viewBox=\"0 0 {total_w} {total_h}\" style=\"font-family: 'Noto Sans CJK KR', 'NanumGothic', 'Malgun Gothic', 'AppleGothic', 'Noto Sans KR', sans-serif; background: #fff;\">"
    )?;

    write_subplot_svg(
        &mut out,
        0.0,
        panel_w,
        total_h,
        "에포크별 손실(Loss) 변화 추이",
        "이진 교차 엔트로피 손실",
        &history.train_loss,
        &history.val_loss,
        "훈련 손실 (Train Loss)",
        "검증 손실 (Val Loss)",
    )?;

    write_subplot_svg(
        &mut out,
        panel_w,
        panel_w,
        total_h,
        "에포크별 이진 분류 정확도(Accuracy) 추이",
        "정확도",
        &history.train_acc,
        &history.val_acc,
        "훈련 정확도 (Train Acc)",
        "검증 정확도 (Val Acc)",
    )?;

    writeln!(out, "</svg>")?;
    out.flush()?;
    println!("[시각화 저장] 학습 곡선 그래프가 '{output_path}'에 저장되었습니다.");
    Ok(())
}

// =====================================================================
// 7. 메인 파이프라인 실행
// =====================================================================
fn main() {
    println!("[환경 설정] 순수 Rust CPU 환경에서 LSTM 학습을 실행합니다.");
    println!("[환경 설정] 한글 폰트 스택(SVG) 설정이 적용되었습니다.");

    let csv_path = env::args()
        .nth(1)
        .unwrap_or_else(|| DEFAULT_CSV_PATH.to_string());

    if !Path::new(&csv_path).exists() {
        eprintln!(
            "데이터 파일을 찾을 수 없습니다: '{csv_path}'\n사용법: cargo run --release --bin lotto_lstm -- [CSV 경로]"
        );
        return;
    }

    // [단계 1] 데이터셋 로드 및 Train/Val 시계열 분할
    let dataset = match prepare_dataset(&csv_path, DEFAULT_VAL_RATIO) {
        Ok(ds) => ds,
        Err(e) => {
            eprintln!("데이터셋 준비 중 오류 발생: {e}");
            return;
        }
    };

    // [단계 2] LSTM 모델 생성 및 요약 출력
    let mut rng = rand::thread_rng();
    let mut model = LottoLstmModel::new(DROPOUT_RATE, &mut rng);
    model.summary();

    // [단계 3] 모델 훈련 실행 (Early Stopping 포함)
    let history = fit_model(
        &mut model,
        &dataset,
        EPOCHS,
        BATCH_SIZE,
        PATIENCE,
        LEARNING_RATE,
        &mut rng,
    );

    // [단계 4] 학습 곡선 SVG 저장
    if let Err(e) = plot_history(&history, HISTORY_SVG_PATH) {
        eprintln!("그래프 저장 중 오류 발생: {e}");
    }

    // [단계 5] 최신 회차 기반 다음 미도래 회차 예측 및 추천 번호 생성
    let latest = dataset
        .rows
        .last()
        .expect("데이터셋에 최소 1개 행이 존재해야 함");
    let latest_round = latest.round;
    let latest_numbers = latest.numbers;
    let next_round = latest_round + 1;

    println!("{}", "=".repeat(60));
    println!("● 현재 데이터상 최신 회차 : {latest_round}회");
    println!("● 최신 회차 실제 당첨번호 : {latest_numbers:?}");
    println!("● 모델이 예측할 목표 회차 : {next_round}회");
    println!("{}", "=".repeat(60));

    let latest_input = numbers_to_ohbin(&latest_numbers);
    let next_pred_probs = model.predict(&latest_input);

    println!("\n[ {next_round}회차 추천 번호 (가중치 확률 기반 비복원 추첨 5세트) ]");
    for set_idx in 1..=5 {
        let nums = sample_numbers_from_probability(
            &next_pred_probs,
            DRAW_COUNT,
            SamplingMethod::Weighted,
            1.0,
            &mut rng,
        );
        println!("  세트 {set_idx}: {nums:?}");
    }

    let top6 = sample_numbers_from_probability(
        &next_pred_probs,
        DRAW_COUNT,
        SamplingMethod::TopK,
        1.0,
        &mut rng,
    );
    println!("\n[ {next_round}회차 모델 예측 확률 상위 TOP 6 번호 ]");
    println!("  TOP 6 : {top6:?}");
    println!("{}", "=".repeat(60));
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;
    use rand::rngs::StdRng;

    #[test]
    fn ohbin_round_trip() {
        let nums = [2, 8, 19, 22, 32, 42];
        let vec = numbers_to_ohbin(&nums);
        assert_eq!(vec.iter().filter(|&&v| v == 1.0).count(), 6);
        assert_eq!(ohbin_to_numbers(&vec), vec![2, 8, 19, 22, 32, 42]);
    }

    #[test]
    fn sampling_returns_unique_sorted_numbers() {
        let mut probs = [0.1_f32; NUM_BALLS];
        probs[0] = 0.9;
        probs[9] = 0.8;
        probs[19] = 0.7;
        probs[29] = 0.6;
        probs[39] = 0.5;
        probs[44] = 0.4;

        let top_k = sample_numbers_from_probability(
            &probs,
            6,
            SamplingMethod::TopK,
            1.0,
            &mut StdRng::seed_from_u64(42),
        );
        assert_eq!(top_k, vec![1, 10, 20, 30, 40, 45]);

        let weighted = sample_numbers_from_probability(
            &probs,
            6,
            SamplingMethod::Weighted,
            1.0,
            &mut StdRng::seed_from_u64(42),
        );
        assert_eq!(weighted.len(), 6);
        for w in weighted.windows(2) {
            assert!(w[0] < w[1]);
        }
        assert!(weighted.iter().all(|&n| (1..=45).contains(&n)));
    }

    #[test]
    fn lstm_backward_matches_finite_difference() {
        let mut rng = StdRng::seed_from_u64(7);
        let mut model = LottoLstmModel::new(0.0, &mut rng);
        let x = numbers_to_ohbin(&[1, 5, 12, 23, 34, 45]);
        let y = numbers_to_ohbin(&[3, 9, 17, 28, 33, 41]);

        model.zero_grad();
        let cache = model.forward(&x, false, &mut rng);
        model.backward(&cache, &y, 1.0 / NUM_BALLS as f32);

        let eps = 1e-3_f32;
        let check_grad = |m: &mut LottoLstmModel, get: fn(&mut LottoLstmModel) -> &mut ParamTensor, idx: usize| {
            let analytic = get(m).grad[idx];
            let orig = get(m).data[idx];

            get(m).data[idx] = orig + eps;
            let (loss_plus, _) = bce_and_hits(&m.predict(&x), &y);

            get(m).data[idx] = orig - eps;
            let (loss_minus, _) = bce_and_hits(&m.predict(&x), &y);

            get(m).data[idx] = orig;

            let numeric = ((loss_plus - loss_minus) / (2.0 * eps as f64 * NUM_BALLS as f64)) as f32;
            let diff = (analytic - numeric).abs();
            assert!(
                diff < 1e-3,
                "gradient mismatch at idx={idx}: analytic={analytic}, numeric={numeric}, diff={diff}"
            );
        };

        check_grad(&mut model, |m| &mut m.dense_w, 0);
        check_grad(&mut model, |m| &mut m.dense_b, 5);
        check_grad(&mut model, |m| &mut m.gate_i.w, 0);
        check_grad(&mut model, |m| &mut m.gate_g.w, 4);
        check_grad(&mut model, |m| &mut m.gate_o.b, 3);
    }
}
