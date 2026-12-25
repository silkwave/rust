use std::collections::BTreeMap;
use std::error::Error;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

use rand::Rng;
use rand::SeedableRng;
use rand::rngs::StdRng;
use rand::seq::SliceRandom;

// =====================================================================
// 모델 및 학습 하이퍼파라미터 기본값
// =====================================================================
pub const NUM_BALLS: usize = 45;
pub const HIDDEN_SIZE: usize = 64;
pub const DRAW_COUNT: usize = 6;
const RICH_FEATURE_SIZE: usize = NUM_BALLS * 2 + 4;
const FREQUENT_SUM_TOP_N: usize = 4;
const MODEL_MAGIC: &[u8; 14] = b"LOTTO_LSTM_V1\0";
const MODEL_FORMAT_VERSION: u32 = 1;
const MIN_LR: f32 = 1e-6;
const RANDOM_TOP6_HIT_RATE: f64 = DRAW_COUNT as f64 / NUM_BALLS as f64;
pub const DEFAULT_SVG_PATH: &str = "./training_history.svg";
pub const DEFAULT_SEQ_LEN: usize = 1;
pub const DEFAULT_VAL_RATIO: f64 = 0.15;
pub const DROPOUT_RATE: f32 = 0.2;
pub const LEARNING_RATE: f32 = 0.001;
pub const DEFAULT_WEIGHT_DECAY: f32 = 0.0001;
pub const DEFAULT_CV_FOLDS: usize = 0;
pub const DEFAULT_EPOCHS: usize = 100;
pub const DEFAULT_BATCH_SIZE: usize = 16;
pub const DEFAULT_PATIENCE: usize = 20;
pub const DEFAULT_TEMPERATURE: f64 = 1.0;
pub const DEFAULT_RECOMMEND_SETS: usize = 5;
pub const DEFAULT_MA_WINDOW: usize = 20;
pub const DEFAULT_GRAD_CLIP: f32 = 0.0;
pub const DEFAULT_LR_PATIENCE: usize = 0;

#[derive(Debug, Clone)]
pub struct LstmConfig {
    pub csv_path: String,
    pub svg_path: String,
    pub seq_len: usize,
    pub val_ratio: f64,
    pub epochs: usize,
    pub batch_size: usize,
    pub patience: usize,
    pub lr: f32,
    pub dropout: f32,
    pub weight_decay: f32,
    pub grad_clip: f32,
    pub lr_patience: usize,
    pub cv_folds: usize,
    pub ma_window: usize,
    pub temperature: f64,
    pub recommend_sets: usize,
    pub rich_features: bool,
    pub seed: Option<u64>,
    pub save_model_path: Option<String>,
    pub load_model_path: Option<String>,
    pub predict_only: bool,
}

impl LstmConfig {
    pub fn with_csv(csv_path: String) -> Self {
        Self {
            csv_path,
            svg_path: DEFAULT_SVG_PATH.to_string(),
            seq_len: DEFAULT_SEQ_LEN,
            val_ratio: DEFAULT_VAL_RATIO,
            epochs: DEFAULT_EPOCHS,
            batch_size: DEFAULT_BATCH_SIZE,
            patience: DEFAULT_PATIENCE,
            lr: LEARNING_RATE,
            dropout: DROPOUT_RATE,
            weight_decay: DEFAULT_WEIGHT_DECAY,
            grad_clip: DEFAULT_GRAD_CLIP,
            lr_patience: DEFAULT_LR_PATIENCE,
            cv_folds: DEFAULT_CV_FOLDS,
            ma_window: DEFAULT_MA_WINDOW,
            temperature: DEFAULT_TEMPERATURE,
            recommend_sets: DEFAULT_RECOMMEND_SETS,
            rich_features: false,
            seed: None,
            save_model_path: None,
            load_model_path: None,
            predict_only: false,
        }
    }
}

// =====================================================================
// 1. 데이터 전처리 및 멀티 타임스텝 시계열 데이터셋 구축
// =====================================================================
#[derive(Debug, Clone)]
struct LottoRow {
    round: u32,
    numbers: [u8; DRAW_COUNT],
    bonus: Option<u8>,
}

pub(crate) const MIN_CSV_COLUMNS: usize = 1 + DRAW_COUNT;

#[derive(Debug, Clone)]
struct Dataset {
    seq_len: usize,
    input_size: usize,
    x_train: Vec<Vec<Vec<f32>>>,
    y_train: Vec<[f32; NUM_BALLS]>,
    x_val: Vec<Vec<Vec<f32>>>,
    y_val: Vec<[f32; NUM_BALLS]>,
    rows: Vec<LottoRow>,
    encoded_rows: Vec<Vec<f32>>,
    skipped_non_contiguous: usize,
}

/// CSV 한 행에서 회차 번호와 1~45 범위의 당첨 번호 6개를 파싱한다.
pub(crate) fn parse_round_and_numbers(
    record: &csv::StringRecord,
) -> Option<(u32, [u8; DRAW_COUNT])> {
    if record.len() < MIN_CSV_COLUMNS {
        return None;
    }

    // 헤더 행("회차,...")은 숫자 파싱이 실패하므로 자동으로 건너뛴다.
    let round = record[0].trim().parse::<u32>().ok()?;
    let mut numbers = [0_u8; DRAW_COUNT];
    for (idx, slot) in numbers.iter_mut().enumerate() {
        let num = record[idx + 1].trim().parse::<u8>().ok()?;
        if !(1..=NUM_BALLS as u8).contains(&num) {
            return None;
        }
        *slot = num;
    }

    Some((round, numbers))
}

fn parse_bonus_number(record: &csv::StringRecord) -> Option<u8> {
    record
        .get(MIN_CSV_COLUMNS)
        .and_then(|s| s.trim().parse::<u8>().ok())
        .filter(|&n| (1..=NUM_BALLS as u8).contains(&n))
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

/// 회차 이력을 입력 피처 벡터 시퀀스로 인코딩한다.
/// - `rich_features == false`: 45차원 멀티-핫
/// - `rich_features == true`: 94차원 (멀티-핫 45 + 미출현 경과 회차 45 + 홀수/고번호/합계/보너스 4)
fn encode_rows(rows: &[LottoRow], rich_features: bool) -> (usize, Vec<Vec<f32>>) {
    if !rich_features {
        let encoded = rows
            .iter()
            .map(|r| numbers_to_ohbin(&r.numbers).to_vec())
            .collect();
        return (NUM_BALLS, encoded);
    }

    let mut gaps = [0_u32; NUM_BALLS];
    let mut encoded = Vec::with_capacity(rows.len());

    for (idx, row) in rows.iter().enumerate() {
        let is_contiguous_from_prev = idx > 0
            && rows[idx - 1].round.checked_add(1) == Some(row.round);
        let step = if is_contiguous_from_prev {
            1
        } else if idx > 0 {
            row.round.saturating_sub(rows[idx - 1].round).max(1)
        } else {
            1
        };
        for gap in &mut gaps {
            *gap = gap.saturating_add(step);
        }

        let mut feat = vec![0.0_f32; RICH_FEATURE_SIZE];
        let mut odd_count = 0_u32;
        let mut high_count = 0_u32;
        let mut sum = 0_u32;

        for &num in &row.numbers {
            let ball_idx = (num - 1) as usize;
            feat[ball_idx] = 1.0;
            gaps[ball_idx] = 0;
            if num % 2 == 1 {
                odd_count += 1;
            }
            if num >= 23 {
                high_count += 1;
            }
            sum += u32::from(num);
        }

        for (i, &gap) in gaps.iter().enumerate() {
            feat[NUM_BALLS + i] = (gap as f32 / 30.0).min(1.0);
        }

        let base = NUM_BALLS * 2;
        feat[base] = odd_count as f32 / DRAW_COUNT as f32;
        feat[base + 1] = high_count as f32 / DRAW_COUNT as f32;
        feat[base + 2] = sum as f32 / 255.0;
        feat[base + 3] = row.bonus.map_or(0.0, |b| b as f32 / NUM_BALLS as f32);
        encoded.push(feat);
    }

    (RICH_FEATURE_SIZE, encoded)
}

/// 로또 이력 행을 (seq_len, input_size) 시계열 윈도우 데이터셋으로 변환한다.
fn build_dataset_from_rows(
    rows: Vec<LottoRow>,
    seq_len: usize,
    val_ratio: f64,
    rich_features: bool,
) -> Result<Dataset, String> {
    if seq_len == 0 {
        return Err("seq_len은 1 이상이어야 합니다.".to_string());
    }
    if rows.len() <= seq_len {
        return Err(format!(
            "seq_len={seq_len} 학습을 위해 최소 {}개 회차 이상의 데이터가 필요합니다 (로드된 회차: {}개).",
            seq_len + 1,
            rows.len()
        ));
    }

    let (input_size, encoded_rows) = encode_rows(&rows, rich_features);
    let targets: Vec<[f32; NUM_BALLS]> = rows
        .iter()
        .map(|r| numbers_to_ohbin(&r.numbers))
        .collect();

    // X[i]: i..i+seq_len 회차 시퀀스, y[i]: i+seq_len 회차 타깃 (연속 회차만 포함)
    let sample_count = rows.len() - seq_len;
    let mut x_all = Vec::with_capacity(sample_count);
    let mut y_all = Vec::with_capacity(sample_count);
    let mut skipped_non_contiguous = 0_usize;

    for i in 0..sample_count {
        let window_rows = &rows[i..=i + seq_len];
        let is_contiguous = window_rows
            .windows(2)
            .all(|w| w[0].round.checked_add(1) == Some(w[1].round));
        if !is_contiguous {
            skipped_non_contiguous += 1;
            continue;
        }
        x_all.push(encoded_rows[i..i + seq_len].to_vec());
        y_all.push(targets[i + seq_len]);
    }

    if x_all.is_empty() {
        return Err(format!(
            "연속된 {}개 회차 구간을 찾을 수 없습니다 (누락 회차를 먼저 수집하거나 --seq-len을 줄여주세요).",
            seq_len + 1
        ));
    }

    // 시계열 순서 보존 분할 (무작위 셔플 없음)
    let split_idx = (((x_all.len() as f64) * (1.0 - val_ratio)) as usize).max(1);
    let x_train = x_all[..split_idx].to_vec();
    let y_train = y_all[..split_idx].to_vec();
    let x_val = x_all[split_idx..].to_vec();
    let y_val = y_all[split_idx..].to_vec();

    Ok(Dataset {
        seq_len,
        input_size,
        x_train,
        y_train,
        x_val,
        y_val,
        rows,
        encoded_rows,
        skipped_non_contiguous,
    })
}

fn read_csv_rows(file_path: &str) -> Result<(Vec<LottoRow>, usize, usize), Box<dyn Error>> {
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .from_path(file_path)?;

    let mut deduped: BTreeMap<u32, ([u8; DRAW_COUNT], Option<u8>)> = BTreeMap::new();
    let mut duplicate_count = 0_usize;
    let mut col_count = 0_usize;

    for result in reader.records() {
        let record = result?;
        let Some((round, numbers)) = parse_round_and_numbers(&record) else {
            continue;
        };
        let bonus = parse_bonus_number(&record);

        col_count = col_count.max(record.len());
        if deduped.insert(round, (numbers, bonus)).is_some() {
            duplicate_count += 1;
        }
    }

    let rows: Vec<LottoRow> = deduped
        .into_iter()
        .map(|(round, (numbers, bonus))| LottoRow {
            round,
            numbers,
            bonus,
        })
        .collect();

    Ok((rows, col_count, duplicate_count))
}

/// CSV 파일에서 로또 당첨 이력을 읽고 (헤더 행이 있으면 자동 건너뜀) 중복 제거 후 시계열 순서를 보존하여 분할한다.
fn prepare_dataset(
    file_path: &str,
    seq_len: usize,
    val_ratio: f64,
    rich_features: bool,
) -> Result<Dataset, Box<dyn Error>> {
    let (rows, col_count, duplicate_count) = read_csv_rows(file_path)?;

    println!(
        "[데이터 로드] 총 {}개 회차의 데이터가 로드되었습니다. (컬럼 수: {col_count})",
        rows.len()
    );
    if duplicate_count > 0 {
        println!("[데이터 정리] 중복 회차 {duplicate_count}건을 제거했습니다.");
    }

    let ds = build_dataset_from_rows(rows, seq_len, val_ratio, rich_features)?;
    if ds.skipped_non_contiguous > 0 {
        println!(
            "[데이터 정리] 누락 회차가 포함된 비연속 윈도우 {}건을 학습에서 제외했습니다.",
            ds.skipped_non_contiguous
        );
    }

    println!(
        "[데이터 분할] 훈련 데이터(Train): {}개 | 검증 데이터(Val): {}개",
        ds.x_train.len(),
        ds.x_val.len()
    );
    println!(
        "              입력 X 형상: ({}, {seq_len}, {}) | 출력 y 형상: ({}, {NUM_BALLS})",
        ds.x_train.len() + ds.x_val.len(),
        ds.input_size,
        ds.y_train.len() + ds.y_val.len()
    );

    Ok(ds)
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
        let len = fan_in * fan_out;
        let data = (0..len).map(|_| rng.gen_range(-limit..=limit)).collect();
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

type GateSnapshot = (Vec<f32>, Vec<f32>, Vec<f32>);

struct ModelMetadata {
    input_size: usize,
    hidden_size: usize,
    output_size: usize,
    seq_len: usize,
    rich_features: bool,
    latest_round: u32,
}

struct ModelWeights {
    gate_i: GateSnapshot,
    gate_f: GateSnapshot,
    gate_g: GateSnapshot,
    gate_o: GateSnapshot,
    dense_w: Vec<f32>,
    dense_b: Vec<f32>,
}

fn write_f32_slice(writer: &mut impl Write, data: &[f32]) -> std::io::Result<()> {
    let len = u32::try_from(data.len())
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "텐서 크기 초과"))?;
    writer.write_all(&len.to_le_bytes())?;
    for &val in data {
        writer.write_all(&val.to_le_bytes())?;
    }
    Ok(())
}

fn read_u32_le(reader: &mut impl Read) -> std::io::Result<u32> {
    let mut buf = [0_u8; 4];
    reader.read_exact(&mut buf)?;
    Ok(u32::from_le_bytes(buf))
}

fn read_f32_vec(reader: &mut impl Read, expected_len: usize, label: &str) -> std::io::Result<Vec<f32>> {
    let len = read_u32_le(reader)? as usize;
    if len != expected_len {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("모델 텐서 '{label}' 길이 불일치: 기대 {expected_len}, 실제 {len}"),
        ));
    }
    let mut data = Vec::with_capacity(len);
    let mut buf = [0_u8; 4];
    for _ in 0..len {
        reader.read_exact(&mut buf)?;
        let val = f32::from_le_bytes(buf);
        if !val.is_finite() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("모델 텐서 '{label}'에 비유한 값(NaN/Inf)이 포함되어 있습니다."),
            ));
        }
        data.push(val);
    }
    Ok(data)
}

fn save_model_file(
    path: &str,
    meta: &ModelMetadata,
    weights: &ModelWeights,
) -> Result<(), Box<dyn Error>> {
    let tmp_path = format!("{path}.tmp");
    let result = (|| -> Result<(), Box<dyn Error>> {
        let file = File::create(&tmp_path)?;
        let mut writer = BufWriter::new(file);
        writer.write_all(MODEL_MAGIC)?;
        writer.write_all(&MODEL_FORMAT_VERSION.to_le_bytes())?;
        writer.write_all(&(meta.input_size as u32).to_le_bytes())?;
        writer.write_all(&(meta.hidden_size as u32).to_le_bytes())?;
        writer.write_all(&(meta.output_size as u32).to_le_bytes())?;
        writer.write_all(&(meta.seq_len as u32).to_le_bytes())?;
        writer.write_all(&[u8::from(meta.rich_features)])?;
        writer.write_all(&meta.latest_round.to_le_bytes())?;

        for gate in [&weights.gate_i, &weights.gate_f, &weights.gate_g, &weights.gate_o] {
            write_f32_slice(&mut writer, &gate.0)?;
            write_f32_slice(&mut writer, &gate.1)?;
            write_f32_slice(&mut writer, &gate.2)?;
        }
        write_f32_slice(&mut writer, &weights.dense_w)?;
        write_f32_slice(&mut writer, &weights.dense_b)?;

        writer.flush()?;
        let file = writer.into_inner().map_err(|e| e.into_error())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp_path, path)?;
        Ok(())
    })();

    if result.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    result
}

fn load_model_file(path: &str) -> Result<(ModelMetadata, ModelWeights), Box<dyn Error>> {
    let file = File::open(path)?;
    let mut reader = BufReader::new(file);

    let mut magic = [0_u8; 14];
    reader.read_exact(&mut magic)?;
    if &magic != MODEL_MAGIC {
        return Err(format!("유효한 lotto 모델 파일이 아닙니다: '{path}'").into());
    }
    let version = read_u32_le(&mut reader)?;
    if version != MODEL_FORMAT_VERSION {
        return Err(format!(
            "지원하지 않는 모델 포맷 버전입니다: {version} (지원: {MODEL_FORMAT_VERSION})"
        )
        .into());
    }

    let input_size = read_u32_le(&mut reader)? as usize;
    let hidden_size = read_u32_le(&mut reader)? as usize;
    let output_size = read_u32_le(&mut reader)? as usize;
    let seq_len = read_u32_le(&mut reader)? as usize;
    let mut rich_flag = [0_u8; 1];
    reader.read_exact(&mut rich_flag)?;
    let rich_features = match rich_flag[0] {
        0 => false,
        1 => true,
        other => return Err(format!("잘못된 rich_features 플래그: {other}").into()),
    };
    let latest_round = read_u32_le(&mut reader)?;

    if hidden_size != HIDDEN_SIZE || output_size != NUM_BALLS {
        return Err(format!(
            "모델 구조 불일치: 저장됨(hidden={hidden_size}, output={output_size}) / 현재 바이너리(hidden={HIDDEN_SIZE}, output={NUM_BALLS})"
        )
        .into());
    }
    let expected_input_size = if rich_features {
        RICH_FEATURE_SIZE
    } else {
        NUM_BALLS
    };
    if input_size != expected_input_size || seq_len == 0 {
        return Err(format!(
            "모델 메타데이터 오류: input_size={input_size}(기대 {expected_input_size}), seq_len={seq_len}"
        )
        .into());
    }

    let w_len = hidden_size * input_size;
    let u_len = hidden_size * hidden_size;
    let b_len = hidden_size;
    let mut read_gate = |name: &str| -> Result<GateSnapshot, Box<dyn Error>> {
        let w = read_f32_vec(&mut reader, w_len, &format!("{name}.w"))?;
        let u = read_f32_vec(&mut reader, u_len, &format!("{name}.u"))?;
        let b = read_f32_vec(&mut reader, b_len, &format!("{name}.b"))?;
        Ok((w, u, b))
    };

    let gate_i = read_gate("gate_i")?;
    let gate_f = read_gate("gate_f")?;
    let gate_g = read_gate("gate_g")?;
    let gate_o = read_gate("gate_o")?;
    let dense_w = read_f32_vec(&mut reader, output_size * hidden_size, "dense_w")?;
    let dense_b = read_f32_vec(&mut reader, output_size, "dense_b")?;

    Ok((
        ModelMetadata {
            input_size,
            hidden_size,
            output_size,
            seq_len,
            rich_features,
            latest_round,
        },
        ModelWeights {
            gate_i,
            gate_f,
            gate_g,
            gate_o,
            dense_w,
            dense_b,
        },
    ))
}

// =====================================================================
// 3. 멀티 타임스텝 LSTM + Dropout + Dense(45, Sigmoid) (BPTT)
// =====================================================================
struct StepCache {
    x: Vec<f32>,
    h_prev: [f32; HIDDEN_SIZE],
    c_prev: [f32; HIDDEN_SIZE],
    i_gate: [f32; HIDDEN_SIZE],
    f_gate: [f32; HIDDEN_SIZE],
    g_gate: [f32; HIDDEN_SIZE],
    o_gate: [f32; HIDDEN_SIZE],
    c_tanh: [f32; HIDDEN_SIZE],
}

impl StepCache {
    fn new(input_size: usize) -> Self {
        Self {
            x: Vec::with_capacity(input_size),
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

struct ForwardCache {
    steps: Vec<StepCache>,
    active_steps: usize,
    dropout_mask: [f32; HIDDEN_SIZE],
    dropped_h: [f32; HIDDEN_SIZE],
    y_hat: [f32; NUM_BALLS],
}

impl ForwardCache {
    fn with_capacity(seq_len: usize) -> Self {
        Self {
            steps: Vec::with_capacity(seq_len),
            active_steps: 0,
            dropout_mask: [1.0_f32; HIDDEN_SIZE],
            dropped_h: [0.0_f32; HIDDEN_SIZE],
            y_hat: [0.0_f32; NUM_BALLS],
        }
    }
}

struct LottoLstmModel {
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
    fn new(input_size: usize, dropout_rate: f32, rng: &mut impl Rng) -> Self {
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

    fn summary(&self, seq_len: usize) {
        let lstm_params = self.gate_i.param_count()
            + self.gate_f.param_count()
            + self.gate_g.param_count()
            + self.gate_o.param_count();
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

    fn zero_grad(&mut self) {
        self.gate_i.zero_grad();
        self.gate_f.zero_grad();
        self.gate_g.zero_grad();
        self.gate_o.zero_grad();
        self.dense_w.zero_grad();
        self.dense_b.zero_grad();
    }

    fn adam_step(&mut self, lr: f32, weight_decay: f32) {
        self.adam_step_count += 1;
        let step = self.adam_step_count;
        let beta1 = 0.9_f32;
        let beta2 = 0.999_f32;
        let eps = 1e-7_f32;

        self.gate_i
            .adam_step(lr, beta1, beta2, eps, weight_decay, step);
        self.gate_f
            .adam_step(lr, beta1, beta2, eps, weight_decay, step);
        self.gate_g
            .adam_step(lr, beta1, beta2, eps, weight_decay, step);
        self.gate_o
            .adam_step(lr, beta1, beta2, eps, weight_decay, step);
        self.dense_w
            .adam_step(lr, beta1, beta2, eps, weight_decay, step);
        self.dense_b.adam_step(lr, beta1, beta2, eps, 0.0, step);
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

    fn clip_gradients(&mut self, max_norm: f32) -> f32 {
        let mut sq_sum = 0.0_f64;
        for gate in [&self.gate_i, &self.gate_f, &self.gate_g, &self.gate_o] {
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
            for gate in [
                &mut self.gate_i,
                &mut self.gate_f,
                &mut self.gate_g,
                &mut self.gate_o,
            ] {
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

    fn forward_into<R: Rng + ?Sized>(
        &self,
        cache: &mut ForwardCache,
        x_seq: &[Vec<f32>],
        rng: Option<&mut R>,
    ) {
        let mut h_prev = [0.0_f32; HIDDEN_SIZE];
        let mut c_prev = [0.0_f32; HIDDEN_SIZE];
        cache.active_steps = x_seq.len();

        for (t, x) in x_seq.iter().enumerate() {
            if cache.steps.len() <= t {
                cache.steps.push(StepCache::new(self.input_size));
            }
            let step = &mut cache.steps[t];
            step.x.clear();
            step.x.extend_from_slice(x);
            step.h_prev = h_prev;
            step.c_prev = c_prev;

            let mut h_curr = [0.0_f32; HIDDEN_SIZE];
            let mut c_curr = [0.0_f32; HIDDEN_SIZE];

            for u in 0..HIDDEN_SIZE {
                let w_row = u * self.input_size;
                let mut sum_i = self.gate_i.b.data[u];
                let mut sum_f = self.gate_f.b.data[u];
                let mut sum_g = self.gate_g.b.data[u];
                let mut sum_o = self.gate_o.b.data[u];

                for (j, &xj) in x.iter().enumerate() {
                    if xj != 0.0 {
                        sum_i += self.gate_i.w.data[w_row + j] * xj;
                        sum_f += self.gate_f.w.data[w_row + j] * xj;
                        sum_g += self.gate_g.w.data[w_row + j] * xj;
                        sum_o += self.gate_o.w.data[w_row + j] * xj;
                    }
                }

                if t > 0 {
                    let u_row = u * HIDDEN_SIZE;
                    for (hj, &hp) in h_prev.iter().enumerate() {
                        sum_i += self.gate_i.u.data[u_row + hj] * hp;
                        sum_f += self.gate_f.u.data[u_row + hj] * hp;
                        sum_g += self.gate_g.u.data[u_row + hj] * hp;
                        sum_o += self.gate_o.u.data[u_row + hj] * hp;
                    }
                }

                let iv = sigmoid(sum_i);
                let fv = sigmoid(sum_f);
                let gv = sum_g.tanh();
                let ov = sigmoid(sum_o);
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

    #[cfg(test)]
    fn forward<R: Rng + ?Sized>(&self, x_seq: &[Vec<f32>], rng: Option<&mut R>) -> ForwardCache {
        let mut cache = ForwardCache::with_capacity(x_seq.len());
        self.forward_into(&mut cache, x_seq, rng);
        cache
    }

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

        let mut dh_next = [0.0_f32; HIDDEN_SIZE];
        for u in 0..HIDDEN_SIZE {
            dh_next[u] = dd[u] * cache.dropout_mask[u];
        }
        let mut dc_next = [0.0_f32; HIDDEN_SIZE];

        for (t, step) in cache.steps[..cache.active_steps].iter().enumerate().rev() {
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

                self.gate_i.b.grad[u] += da_i;
                self.gate_f.b.grad[u] += da_f;
                self.gate_g.b.grad[u] += da_g;
                self.gate_o.b.grad[u] += da_o;

                let w_row = u * self.input_size;
                for (j, &xj) in step.x.iter().enumerate() {
                    if xj != 0.0 {
                        self.gate_i.w.grad[w_row + j] += da_i * xj;
                        self.gate_f.w.grad[w_row + j] += da_f * xj;
                        self.gate_g.w.grad[w_row + j] += da_g * xj;
                        self.gate_o.w.grad[w_row + j] += da_o * xj;
                    }
                }

                if t > 0 {
                    let u_row = u * HIDDEN_SIZE;
                    dc_prev[u] = dc * fv;
                    for hj in 0..HIDDEN_SIZE {
                        let hp = step.h_prev[hj];
                        self.gate_i.u.grad[u_row + hj] += da_i * hp;
                        self.gate_f.u.grad[u_row + hj] += da_f * hp;
                        self.gate_g.u.grad[u_row + hj] += da_g * hp;
                        self.gate_o.u.grad[u_row + hj] += da_o * hp;

                        dh_prev[hj] += self.gate_i.u.data[u_row + hj] * da_i
                            + self.gate_f.u.data[u_row + hj] * da_f
                            + self.gate_g.u.data[u_row + hj] * da_g
                            + self.gate_o.u.data[u_row + hj] * da_o;
                    }
                }
            }

            dh_next = dh_prev;
            dc_next = dc_prev;
        }
    }

    fn predict(&self, x_seq: &[Vec<f32>]) -> [f32; NUM_BALLS] {
        let mut cache = ForwardCache::with_capacity(x_seq.len());
        self.forward_into::<StdRng>(&mut cache, x_seq, None);
        cache.y_hat
    }

    fn evaluate(&self, xs: &[Vec<Vec<f32>>], ys: &[[f32; NUM_BALLS]]) -> (f32, f32) {
        if xs.is_empty() {
            return (0.0, 0.0);
        }
        let mut cache = ForwardCache::with_capacity(xs[0].len());
        let mut total_loss = 0.0_f64;
        let mut total_hits = 0_usize;
        let total_elems = xs.len() * NUM_BALLS;

        for (x_seq, y) in xs.iter().zip(ys.iter()) {
            self.forward_into::<StdRng>(&mut cache, x_seq, None);
            let (loss, hits) = bce_and_hits(&cache.y_hat, y);
            total_loss += loss;
            total_hits += hits;
        }

        (
            (total_loss / total_elems as f64) as f32,
            total_hits as f32 / (xs.len() * DRAW_COUNT) as f32,
        )
    }
}

/// 예측 점수 상위 `count`개 인덱스(0-based)를 점수 내림차순으로 반환한다.
/// 동점일 때는 작은 인덱스를 우선해 재현 가능하게 선택한다.
fn top_k_indices(y_hat: &[f32; NUM_BALLS], count: usize) -> Vec<usize> {
    let mut ranked: Vec<usize> = (0..NUM_BALLS).collect();
    ranked.sort_unstable_by(|&a, &b| y_hat[b].total_cmp(&y_hat[a]).then_with(|| a.cmp(&b)));
    ranked.truncate(count.min(NUM_BALLS));
    ranked
}

/// 예측 점수 상위 6개 번호 중 실제 당첨 번호의 개수를 센다.
fn top6_hit_count(y_hat: &[f32; NUM_BALLS], y: &[f32; NUM_BALLS]) -> usize {
    top_k_indices(y_hat, DRAW_COUNT)
        .iter()
        .filter(|&&idx| y[idx] >= 0.5)
        .count()
}

fn target_number_sum(y: &[f32; NUM_BALLS]) -> usize {
    // 타깃 멀티 핫 벡터에서 당첨 번호의 실제 번호값을 더한다.
    y.iter()
        .enumerate()
        .filter_map(|(idx, &is_drawn)| (is_drawn >= 0.5).then_some(idx + 1))
        .sum()
}

fn predicted_top6_sum(y_hat: &[f32; NUM_BALLS]) -> usize {
    top_k_indices(y_hat, DRAW_COUNT)
        .iter()
        .map(|&idx| idx + 1)
        .sum()
}

/// 훈련 데이터(또는 전체 회차)에서 출현 빈도 상위 `top_n`개 합계를 오름차순으로 계산한다.
fn compute_frequent_draw_sums(ys: &[[f32; NUM_BALLS]], top_n: usize) -> Vec<usize> {
    let mut freq: BTreeMap<usize, usize> = BTreeMap::new();
    for y in ys {
        let sum = target_number_sum(y);
        *freq.entry(sum).or_insert(0) += 1;
    }
    let mut ranked: Vec<(usize, usize)> = freq.into_iter().collect();
    ranked.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut top: Vec<usize> = ranked.into_iter().take(top_n).map(|(sum, _)| sum).collect();
    top.sort_unstable();
    top
}

fn compute_frequent_draw_sums_from_rows(rows: &[LottoRow], top_n: usize) -> Vec<usize> {
    let mut freq: BTreeMap<usize, usize> = BTreeMap::new();
    for row in rows {
        let sum: usize = row.numbers.iter().map(|&n| usize::from(n)).sum();
        *freq.entry(sum).or_insert(0) += 1;
    }
    let mut ranked: Vec<(usize, usize)> = freq.into_iter().collect();
    ranked.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut top: Vec<usize> = ranked.into_iter().take(top_n).map(|(sum, _)| sum).collect();
    top.sort_unstable();
    top
}

fn is_frequent_draw_sum(sum: usize, frequent_sums: &[usize]) -> bool {
    frequent_sums.contains(&sum)
}

fn top6_sum_matches(y_hat: &[f32; NUM_BALLS], y: &[f32; NUM_BALLS]) -> bool {
    // 번호별 적중 개수와 별도로, 두 6개 번호 합계가 완전히 같을 때만 true다.
    predicted_top6_sum(y_hat) == target_number_sum(y)
}

/// TOP 6 예측 합계가 실제 당첨 번호 합계와 정확히 같은 비율을 계산한다.
fn evaluate_top6_sum_accuracy(
    model: &LottoLstmModel,
    xs: &[Vec<Vec<f32>>],
    ys: &[[f32; NUM_BALLS]],
) -> Option<(usize, usize, f64)> {
    // 검증 회차별 TOP 6 합계를 실제 당첨 합계와 비교해 정확 일치 횟수를 센다.
    let pairs = xs.len().min(ys.len());
    if pairs == 0 {
        return None;
    }

    let mut exact_matches = 0_usize;
    for (x_seq, y) in xs.iter().zip(ys.iter()).take(pairs) {
        if top6_sum_matches(&model.predict(x_seq), y) {
            exact_matches += 1;
        }
    }

    Some((exact_matches, pairs, exact_matches as f64 / pairs as f64))
}

/// TOP 6 합계가 지정된 빈출 합계 집합에 속하는 비율.
fn evaluate_top6_frequent_sum_rate(
    model: &LottoLstmModel,
    xs: &[Vec<Vec<f32>>],
    frequent_sums: &[usize],
) -> Option<f64> {
    if xs.is_empty() || frequent_sums.is_empty() {
        return None;
    }

    let mut matches = 0_usize;
    for x_seq in xs {
        if is_frequent_draw_sum(predicted_top6_sum(&model.predict(x_seq)), frequent_sums) {
            matches += 1;
        }
    }
    Some(matches as f64 / xs.len() as f64)
}

/// 합계별로 1~45에서 서로 다른 6개 번호를 고르는 조합 수를 반환한다.
fn six_number_combination_counts_by_sum() -> Vec<u64> {
    // ways[k][sum]은 1~45에서 서로 다른 k개 번호를 골라 합이 sum인 조합 수다.
    const MAX_SUM: usize = NUM_BALLS * DRAW_COUNT;
    let mut ways = vec![vec![0_u64; MAX_SUM + 1]; DRAW_COUNT + 1];
    ways[0][0] = 1;
    for number in 1..=NUM_BALLS {
        for count in (1..=DRAW_COUNT).rev() {
            for sum in (number..=MAX_SUM).rev() {
                ways[count][sum] += ways[count - 1][sum - number];
            }
        }
    }
    ways.pop().expect("조합 수 테이블에 6개 번호 행이 존재해야 함")
}

/// 검증 실제 합계와 같은 합계를 균등 무작위 6개 번호가 만들 확률.
fn random_sum_match_baseline(ys: &[[f32; NUM_BALLS]], counts: &[u64]) -> Option<f64> {
    if ys.is_empty() {
        return None;
    }

    let total_combinations: u64 = counts.iter().sum();
    let total_match_probability: f64 = ys
        .iter()
        .map(|target| counts[target_number_sum(target)] as f64 / total_combinations as f64)
        .sum();
    Some(total_match_probability / ys.len() as f64)
}

/// 균등 무작위 6개 번호 합계가 지정된 빈출 합계 중 하나일 확률.
fn random_frequent_sum_baseline(counts: &[u64], frequent_sums: &[usize]) -> f64 {
    let total: u64 = counts.iter().sum();
    frequent_sums.iter().map(|&sum| counts[sum]).sum::<u64>() as f64 / total as f64
}

fn bce_and_hits(y_hat: &[f32; NUM_BALLS], y: &[f32; NUM_BALLS]) -> (f64, usize) {
    let eps = 1e-7_f64;
    let mut loss_sum = 0.0_f64;

    for (&p, &t) in y_hat.iter().zip(y.iter()) {
        let pf = (p as f64).clamp(eps, 1.0 - eps);
        let tf = t as f64;
        loss_sum -= tf * pf.ln() + (1.0 - tf) * (1.0 - pf).ln();
    }

    (loss_sum, top6_hit_count(y_hat, y))
}

// =====================================================================
// 4. 훈련 루프 및 조기 종료(Early Stopping)
// =====================================================================
struct TrainingHistory {
    train_loss: Vec<f32>,
    val_loss: Vec<f32>,
    train_hit_rate: Vec<f32>,
    val_hit_rate: Vec<f32>,
}

struct BaselineMetrics {
    loss: f32,
    hit_rate: f32,
}

fn probs_from_counts(counts: &[f64; NUM_BALLS], rounds: usize) -> [f32; NUM_BALLS] {
    let prior_total = NUM_BALLS as f64 / DRAW_COUNT as f64;
    let denom = rounds as f64 + prior_total;
    let mut probs = [0.0_f32; NUM_BALLS];
    for (p, &c) in probs.iter_mut().zip(counts.iter()) {
        *p = ((c + 1.0) / denom) as f32;
    }
    probs
}

/// 인과적(causal) 전체 출현 빈도 베이스라인:
/// 훈련 타깃으로 초기 빈도를 만든 뒤, 각 검증 회차 평가 후 실제 당첨을 누적한다.
fn evaluate_causal_frequency_baseline(
    y_train: &[[f32; NUM_BALLS]],
    y_val: &[[f32; NUM_BALLS]],
) -> Option<BaselineMetrics> {
    if y_val.is_empty() {
        return None;
    }
    let mut counts = [0.0_f64; NUM_BALLS];
    let mut seen_rounds = 0_usize;
    for y in y_train {
        for (c, &v) in counts.iter_mut().zip(y.iter()) {
            *c += v as f64;
        }
        seen_rounds += 1;
    }

    let mut total_loss = 0.0_f64;
    let mut total_hits = 0_usize;
    for y in y_val {
        let probs = probs_from_counts(&counts, seen_rounds);
        let (loss, hits) = bce_and_hits(&probs, y);
        total_loss += loss;
        total_hits += hits;

        for (c, &v) in counts.iter_mut().zip(y.iter()) {
            *c += v as f64;
        }
        seen_rounds += 1;
    }

    Some(BaselineMetrics {
        loss: (total_loss / (y_val.len() * NUM_BALLS) as f64) as f32,
        hit_rate: total_hits as f32 / (y_val.len() * DRAW_COUNT) as f32,
    })
}

/// 인과적(causal) 최근 N회 이동평균 베이스라인.
fn evaluate_causal_moving_avg_baseline(
    y_train: &[[f32; NUM_BALLS]],
    y_val: &[[f32; NUM_BALLS]],
    window: usize,
) -> Option<BaselineMetrics> {
    if y_val.is_empty() || window == 0 {
        return None;
    }
    let mut history: Vec<[f32; NUM_BALLS]> = y_train
        .iter()
        .rev()
        .take(window)
        .rev()
        .copied()
        .collect();
    let mut total_loss = 0.0_f64;
    let mut total_hits = 0_usize;

    for y in y_val {
        let mut counts = [0.0_f64; NUM_BALLS];
        for h in &history {
            for (c, &v) in counts.iter_mut().zip(h.iter()) {
                *c += v as f64;
            }
        }
        let probs = probs_from_counts(&counts, history.len());
        let (loss, hits) = bce_and_hits(&probs, y);
        total_loss += loss;
        total_hits += hits;

        history.push(*y);
        if history.len() > window {
            history.remove(0);
        }
    }

    Some(BaselineMetrics {
        loss: (total_loss / (y_val.len() * NUM_BALLS) as f64) as f32,
        hit_rate: total_hits as f32 / (y_val.len() * DRAW_COUNT) as f32,
    })
}

#[allow(clippy::too_many_arguments)]
fn fit_model(
    model: &mut LottoLstmModel,
    dataset: &Dataset,
    epochs: usize,
    batch_size: usize,
    patience: usize,
    lr: f32,
    weight_decay: f32,
    grad_clip: f32,
    lr_patience: usize,
    verbose: bool,
    rng: &mut impl Rng,
) -> TrainingHistory {
    let n_train = dataset.x_train.len();
    let has_val = !dataset.x_val.is_empty();
    let mut indices: Vec<usize> = (0..n_train).collect();

    let mut history = TrainingHistory {
        train_loss: Vec::with_capacity(epochs),
        val_loss: Vec::with_capacity(epochs),
        train_hit_rate: Vec::with_capacity(epochs),
        val_hit_rate: Vec::with_capacity(epochs),
    };

    let mut best_val_loss = f32::INFINITY;
    let mut best_epoch = 0_usize;
    let mut best_weights: Option<ModelWeights> = None;
    let mut wait = 0_usize;
    let mut lr_wait = 0_usize;
    let mut current_lr = lr;
    let mut cache = ForwardCache::with_capacity(dataset.seq_len);

    for epoch in 1..=epochs {
        indices.shuffle(rng);

        let mut train_loss_sum = 0.0_f64;
        let mut train_hits = 0_usize;

        for batch in indices.chunks(batch_size) {
            model.zero_grad();
            let batch_scale = 1.0 / (batch.len() * NUM_BALLS) as f32;

            for &idx in batch {
                let x_seq = &dataset.x_train[idx];
                let y = &dataset.y_train[idx];
                model.forward_into(&mut cache, x_seq, Some(rng));
                let (loss, hits) = bce_and_hits(&cache.y_hat, y);
                train_loss_sum += loss;
                train_hits += hits;
                model.backward(&cache, y, batch_scale);
            }

            if grad_clip > 0.0 {
                model.clip_gradients(grad_clip);
            }
            model.adam_step(current_lr, weight_decay);
        }

        let total_train_elems = n_train * NUM_BALLS;
        let tr_loss = (train_loss_sum / total_train_elems as f64) as f32;
        let tr_hit_rate = train_hits as f32 / (n_train * DRAW_COUNT) as f32;

        history.train_loss.push(tr_loss);
        history.train_hit_rate.push(tr_hit_rate);

        if has_val {
            let (va_loss, va_hit_rate) = model.evaluate(&dataset.x_val, &dataset.y_val);
            history.val_loss.push(va_loss);
            history.val_hit_rate.push(va_hit_rate);

            if verbose {
                println!(
                    "Epoch {epoch:>3}/{epochs} - loss: {tr_loss:.4} - train TOP6 적중률: {:.2}% ({:.3}개/회차) - val_loss: {va_loss:.4} - val TOP6 적중률: {:.2}% ({:.3}개/회차) - lr: {current_lr:.6}",
                    tr_hit_rate * 100.0,
                    tr_hit_rate * DRAW_COUNT as f32,
                    va_hit_rate * 100.0,
                    va_hit_rate * DRAW_COUNT as f32,
                );
            }

            if va_loss < best_val_loss {
                best_val_loss = va_loss;
                best_epoch = epoch;
                best_weights = Some(model.snapshot());
                wait = 0;
                lr_wait = 0;
            } else {
                wait += 1;
                lr_wait += 1;
                if lr_patience > 0 && lr_wait >= lr_patience && current_lr > MIN_LR {
                    let next_lr = (current_lr * 0.5).max(MIN_LR);
                    if verbose {
                        println!(
                            "Epoch {epoch}: ReduceLROnPlateau (lr: {current_lr:.6} -> {next_lr:.6})"
                        );
                    }
                    current_lr = next_lr;
                    lr_wait = 0;
                }
                if wait >= patience {
                    if verbose {
                        println!(
                            "Epoch {epoch}: early stopping (최적 val_loss: {best_val_loss:.4} at epoch {best_epoch})"
                        );
                    }
                    break;
                }
            }
        } else if verbose {
            println!(
                "Epoch {epoch:>3}/{epochs} - loss: {tr_loss:.4} - train TOP6 적중률: {:.2}% ({:.3}개/회차)",
                tr_hit_rate * 100.0,
                tr_hit_rate * DRAW_COUNT as f32,
            );
        }
    }

    if let Some(weights) = best_weights {
        if verbose {
            println!("Restoring model weights from the end of the best epoch: {best_epoch}.");
        }
        model.restore(&weights);
    }

    history
}

fn mean_and_std(values: &[f32]) -> (f32, f32) {
    if values.is_empty() {
        return (0.0, 0.0);
    }
    let n = values.len() as f32;
    let mean = values.iter().sum::<f32>() / n;
    let var = values.iter().map(|&v| (v - mean) * (v - mean)).sum::<f32>() / n;
    (mean, var.sqrt())
}

fn run_walk_forward_cv(cfg: &LstmConfig, dataset: &Dataset, base_seed: Option<u64>, rng: &mut StdRng) {
    let mut x_all = dataset.x_train.clone();
    x_all.extend_from_slice(&dataset.x_val);
    let mut y_all = dataset.y_train.clone();
    y_all.extend_from_slice(&dataset.y_val);

    let total = x_all.len();
    let folds = cfg.cv_folds;
    let ma_window = cfg.ma_window;
    let val_size = total / (folds + 1);
    if val_size == 0 {
        println!(
            "[워크-포워드 CV] 건너뜀: 샘플 수({total})가 {folds}-fold 검증에 부족합니다."
        );
        return;
    }

    println!();
    println!(
        "[워크-포워드 CV] Expanding Window {folds}-fold 교차검증 시작 (총 {total}개 윈도우, fold 검증 크기 약 {val_size}개)"
    );

    let mut lstm_losses = Vec::with_capacity(folds);
    let mut lstm_hits = Vec::with_capacity(folds);
    let mut freq_hits = Vec::with_capacity(folds);
    let mut ma_hits = Vec::with_capacity(folds);

    for fold in 0..folds {
        let train_end = val_size * (fold + 1);
        let val_end = if fold + 1 == folds {
            total
        } else {
            train_end + val_size
        };

        let fold_ds = Dataset {
            seq_len: dataset.seq_len,
            input_size: dataset.input_size,
            x_train: x_all[..train_end].to_vec(),
            y_train: y_all[..train_end].to_vec(),
            x_val: x_all[train_end..val_end].to_vec(),
            y_val: y_all[train_end..val_end].to_vec(),
            rows: Vec::new(),
            encoded_rows: Vec::new(),
            skipped_non_contiguous: 0,
        };

        let mut derived_rng;
        let fold_rng: &mut StdRng = if let Some(seed) = base_seed {
            derived_rng = StdRng::seed_from_u64(seed.wrapping_add(fold as u64 + 1));
            &mut derived_rng
        } else {
            rng
        };

        let mut model = LottoLstmModel::new(dataset.input_size, cfg.dropout, fold_rng);
        fit_model(
            &mut model,
            &fold_ds,
            cfg.epochs,
            cfg.batch_size,
            cfg.patience,
            cfg.lr,
            cfg.weight_decay,
            cfg.grad_clip,
            cfg.lr_patience,
            false,
            fold_rng,
        );

        let (va_loss, va_hit_rate) = model.evaluate(&fold_ds.x_val, &fold_ds.y_val);
        let freq_hr = evaluate_causal_frequency_baseline(&fold_ds.y_train, &fold_ds.y_val)
            .map_or(0.0, |m| m.hit_rate);
        let ma_hr =
            evaluate_causal_moving_avg_baseline(&fold_ds.y_train, &fold_ds.y_val, ma_window)
                .map_or(0.0, |m| m.hit_rate);

        println!(
            "  Fold {}/{folds} (train {train_end}, val {}) - LSTM: {:.2}% (loss {va_loss:.4}) | 빈도: {:.2}% | MA({ma_window}): {:.2}%",
            fold + 1,
            val_end - train_end,
            va_hit_rate * 100.0,
            freq_hr * 100.0,
            ma_hr * 100.0,
        );

        lstm_losses.push(va_loss);
        lstm_hits.push(va_hit_rate);
        freq_hits.push(freq_hr);
        ma_hits.push(ma_hr);
    }

    let (loss_mean, loss_std) = mean_and_std(&lstm_losses);
    let (lstm_mean, lstm_std) = mean_and_std(&lstm_hits);
    let (freq_mean, freq_std) = mean_and_std(&freq_hits);
    let (ma_mean, ma_std) = mean_and_std(&ma_hits);
    println!(
        "[워크-포워드 CV 요약] LSTM TOP6: {:.2}% ± {:.2}% (평균 {:.3}개, loss {loss_mean:.4} ± {loss_std:.4})",
        lstm_mean * 100.0,
        lstm_std * 100.0,
        lstm_mean * DRAW_COUNT as f32,
    );
    println!(
        "                       빈도 기준: {:.2}% ± {:.2}% | MA({ma_window}) 기준: {:.2}% ± {:.2}% | 무작위: {:.2}%",
        freq_mean * 100.0,
        freq_std * 100.0,
        ma_mean * 100.0,
        ma_std * 100.0,
        RANDOM_TOP6_HIT_RATE * 100.0,
    );
}

// =====================================================================
// 5. 예측 확률 기반 로또 번호 추첨 알고리즘
// =====================================================================
#[derive(Copy, Clone)]
enum SamplingMethod {
    Weighted,
    TopK,
}

fn sample_numbers_from_probability(
    nums_prob: &[f32; NUM_BALLS],
    count: usize,
    method: SamplingMethod,
    temperature: f64,
    rng: &mut impl Rng,
) -> Vec<usize> {
    let count = count.min(NUM_BALLS);

    if matches!(method, SamplingMethod::TopK) {
        let mut selected: Vec<usize> = top_k_indices(nums_prob, count)
            .into_iter()
            .map(|idx| idx + 1)
            .collect();
        selected.sort_unstable();
        return selected;
    }

    let temp = if temperature.is_finite() {
        temperature.max(1e-5)
    } else {
        1.0
    };
    let log_probs: Vec<f64> = nums_prob
        .iter()
        .map(|&p| {
            let safe_p = if p.is_finite() {
                (p as f64).clamp(1e-7, 1.0)
            } else {
                1e-7
            };
            safe_p.ln() / temp
        })
        .collect();
    let max_log = log_probs
        .iter()
        .copied()
        .filter(|v| v.is_finite())
        .fold(f64::NEG_INFINITY, f64::max);

    let mut weights: Vec<(usize, f64)> = log_probs
        .into_iter()
        .enumerate()
        .map(|(i, lp)| {
            let w = (lp - max_log).exp();
            (i + 1, if w.is_finite() { w } else { 0.0 })
        })
        .collect();

    let mut selected = Vec::with_capacity(count);
    for _ in 0..count {
        let total: f64 = weights.iter().map(|(_, w)| *w).sum();
        let pick_idx = if !total.is_finite() || total <= 0.0 {
            rng.gen_range(0..weights.len())
        } else {
            let mut threshold = rng.gen_range(0.0..total);
            let mut chosen = weights.len() - 1;

            for (idx, (_, w)) in weights.iter().enumerate() {
                if threshold < *w {
                    chosen = idx;
                    break;
                }
                threshold -= *w;
            }
            chosen
        };

        let (num, _) = weights.swap_remove(pick_idx);
        selected.push(num);
    }

    selected.sort_unstable();
    selected
}

/// 검증 회차마다 가중치 기반 추천 세트를 만들고 번호 적중 및 합계 지표를 계산한다.
fn evaluate_weighted_five_sets(
    model: &LottoLstmModel,
    xs: &[Vec<Vec<f32>>],
    ys: &[[f32; NUM_BALLS]],
    frequent_sums: &[usize],
    recommend_sets: usize,
    temperature: f64,
) -> Option<(f32, f32, f32, f32)> {
    if xs.is_empty() || ys.is_empty() || recommend_sets == 0 {
        return None;
    }

    // 고정 시드로 검증 추천을 재현 가능하게 만든다.
    let mut rng = StdRng::seed_from_u64(42);
    let mut total_hits = 0_usize;
    let mut total_sets = 0_usize;
    let mut total_sum_matches = 0_usize;
    let mut total_frequent_sum_matches = 0_usize;

    for (x_seq, y) in xs.iter().zip(ys.iter()) {
        let probs = model.predict(x_seq);
        for _ in 0..recommend_sets {
            let nums = sample_numbers_from_probability(
                &probs,
                DRAW_COUNT,
                SamplingMethod::Weighted,
                temperature,
                &mut rng,
            );
            total_hits += nums.iter().filter(|&&n| y[n - 1] >= 0.5).count();
            let predicted_sum: usize = nums.iter().sum();
            // 실제 합계와 정확히 같을 때만 합계 적중으로 센다.
            if predicted_sum == target_number_sum(y) {
                total_sum_matches += 1;
            }
            // 빈출 합계 부합은 실제 회차 일치와 별도의 지표다.
            if is_frequent_draw_sum(predicted_sum, frequent_sums) {
                total_frequent_sum_matches += 1;
            }
            total_sets += 1;
        }
    }

    let avg_hits = total_hits as f32 / total_sets as f32;
    Some((
        avg_hits,
        avg_hits / DRAW_COUNT as f32,
        total_sum_matches as f32 / total_sets as f32,
        total_frequent_sum_matches as f32 / total_sets as f32,
    ))
}

// =====================================================================
// 6. 학습 곡선 SVG 시각화 (외부 그래픽/폰트 의존성 없음)
// =====================================================================
fn escape_svg_text(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            _ => escaped.push(ch),
        }
    }
    escaped
}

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
    reference_line: Option<(f64, &str)>,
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
    if let Some((reference, _)) = reference_line {
        min_v = min_v.min(reference);
        max_v = max_v.max(reference);
    }
    let margin = ((max_v - min_v) * 0.08).max(0.01);
    let y_min = (min_v - margin).max(0.0);
    let y_max = max_v + margin;

    let title = escape_svg_text(title);
    let y_label = escape_svg_text(y_label);
    let train_label = escape_svg_text(train_label);
    let val_label = escape_svg_text(val_label);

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

    if let Some((reference, label)) = reference_line {
        let label = escape_svg_text(label);
        let y = y_top + plot_h * (1.0 - (reference - y_min) / (y_max - y_min).max(1e-9));
        writeln!(
            out,
            "<line x1=\"{x_left:.1}\" y1=\"{y:.1}\" x2=\"{:.1}\" y2=\"{y:.1}\" stroke=\"#d97706\" stroke-width=\"1.5\" stroke-dasharray=\"3,4\"/>",
            x_left + plot_w
        )?;
        writeln!(
            out,
            "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" font-size=\"10\" fill=\"#b45309\">{label}</text>",
            x_left + plot_w - 4.0,
            y - 4.0
        )?;
    }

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

    writeln!(
        out,
        "<rect x=\"{x_left:.1}\" y=\"{y_top:.1}\" width=\"{plot_w:.1}\" height=\"{plot_h:.1}\" fill=\"none\" stroke=\"#444\" stroke-width=\"1.2\"/>"
    )?;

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
        None,
    )?;

    write_subplot_svg(
        &mut out,
        panel_w,
        panel_w,
        total_h,
        "TOP 6 적중률 (무작위 기준 13.33%)",
        "맞힌 번호 / 예측 번호 6개",
        &history.train_hit_rate,
        &history.val_hit_rate,
        "훈련 TOP 6 적중률",
        "검증 TOP 6 적중률",
        Some((RANDOM_TOP6_HIT_RATE, "무작위 기준 13.33%")),
    )?;

    writeln!(out, "</svg>")?;
    out.flush()?;
    println!("[시각화 저장] 학습 곡선 그래프가 '{output_path}'에 저장되었습니다.");
    Ok(())
}

// =====================================================================
// 7. 통합 파이프라인 진입점
// =====================================================================
fn print_predictions(
    model: &LottoLstmModel,
    rows: &[LottoRow],
    encoded_rows: &[Vec<f32>],
    seq_len: usize,
    frequent_sums: &[usize],
    cfg: &LstmConfig,
    rng: &mut impl Rng,
) {
    let recommend_sets = cfg.recommend_sets;
    let temperature = cfg.temperature;
    let input_rows = &rows[rows.len() - seq_len..];
    let input_is_contiguous = input_rows
        .windows(2)
        .all(|w| w[0].round.checked_add(1) == Some(w[1].round));
    if !input_is_contiguous {
        eprintln!(
            "경고: 예측 입력으로 쓰인 최근 {seq_len}개 회차에 누락 구간이 포함되어 있습니다. 누락 회차를 보충하려면 --fill-gaps 옵션을 사용하세요."
        );
    }
    let first_input_round = input_rows[0].round;
    let latest = input_rows
        .last()
        .expect("데이터셋에 최소 1개 행이 존재해야 함");
    let latest_round = latest.round;
    let latest_numbers = latest.numbers;
    let latest_sum: u32 = latest_numbers.iter().map(|&n| u32::from(n)).sum();
    let next_round = latest_round + 1;

    println!("{}", "=".repeat(60));
    if seq_len > 1 {
        println!(
            "● 입력으로 사용된 최근 회차: {first_input_round}회 ~ {latest_round}회 (총 {seq_len}회차)"
        );
    }
    println!("● 현재 데이터상 최신 회차 : {latest_round}회");
    println!("● 최신 회차 실제 당첨번호 : {latest_numbers:?} (합계: {latest_sum})");
    println!("● 모델이 예측할 목표 회차 : {next_round}회");
    println!("● 참고 빈출 합계(상위 {FREQUENT_SUM_TOP_N}): {frequent_sums:?}");
    println!("{}", "=".repeat(60));

    let latest_seq = &encoded_rows[encoded_rows.len() - seq_len..];
    let next_pred_probs = model.predict(latest_seq);

    println!(
        "\n[ {next_round}회차 추천 번호 (가중치 확률 기반 비복원 추첨 {recommend_sets}세트, temp={temperature}) ]"
    );
    for set_idx in 1..=recommend_sets {
        let nums = sample_numbers_from_probability(
            &next_pred_probs,
            DRAW_COUNT,
            SamplingMethod::Weighted,
            temperature,
            rng,
        );
        let sum: usize = nums.iter().sum();
        let frequent_suffix = if is_frequent_draw_sum(sum, frequent_sums) {
            ", 빈출 합계"
        } else {
            ""
        };
        println!("  세트 {set_idx}: {nums:?} (합계: {sum}{frequent_suffix})");
    }

    let top6 = sample_numbers_from_probability(
        &next_pred_probs,
        DRAW_COUNT,
        SamplingMethod::TopK,
        temperature,
        rng,
    );
    println!("\n[ {next_round}회차 모델 예측 확률 상위 TOP 6 번호 ]");
    let top6_sum: usize = top6.iter().sum();
    let frequent_suffix = if is_frequent_draw_sum(top6_sum, frequent_sums) {
        ", 빈출 합계"
    } else {
        ""
    };
    println!("  TOP 6 : {top6:?} (합계: {top6_sum}{frequent_suffix})");
    println!("{}", "=".repeat(60));
}

pub fn run_pipeline(cfg: &LstmConfig) -> Result<(), Box<dyn Error>> {
    println!();
    if !Path::new(&cfg.csv_path).exists() {
        return Err(format!("데이터 파일을 찾을 수 없습니다: '{}'", cfg.csv_path).into());
    }

    let mut rng = match cfg.seed {
        Some(seed) => {
            println!("[환경 설정] 난수 시드 고정: {seed}");
            StdRng::seed_from_u64(seed)
        }
        None => StdRng::from_entropy(),
    };

    if cfg.predict_only {
        let model_path = cfg
            .load_model_path
            .as_deref()
            .ok_or("--predict-only 사용 시 --load-model <경로>가 필요합니다.")?;
        let (meta, weights) = load_model_file(model_path)?;
        let (rows, col_count, duplicate_count) = read_csv_rows(&cfg.csv_path)?;
        println!(
            "[추론 단독 모드] 모델 로드 완료: '{model_path}' (input={}, hidden={HIDDEN_SIZE}, seq_len={}, rich_features={}, 학습 최신 회차={}회)",
            meta.input_size, meta.seq_len, meta.rich_features, meta.latest_round
        );
        println!(
            "[데이터 로드] 총 {}개 회차의 데이터가 로드되었습니다. (컬럼 수: {col_count})",
            rows.len()
        );
        if duplicate_count > 0 {
            println!("[데이터 정리] 중복 회차 {duplicate_count}건을 제거했습니다.");
        }
        if rows.len() < meta.seq_len {
            return Err(format!(
                "추론을 위해 최소 {}개 회차 데이터가 필요합니다 (현재: {}건).",
                meta.seq_len,
                rows.len()
            )
            .into());
        }

        let (_, encoded_rows) = encode_rows(&rows, meta.rich_features);
        let mut model = LottoLstmModel::new(meta.input_size, 0.0, &mut rng);
        model.restore(&weights);
        let frequent_sums = compute_frequent_draw_sums_from_rows(&rows, FREQUENT_SUM_TOP_N);
        print_predictions(
            &model,
            &rows,
            &encoded_rows,
            meta.seq_len,
            &frequent_sums,
            cfg,
            &mut rng,
        );
        return Ok(());
    }

    let feature_mode = if cfg.rich_features {
        format!("확장({RICH_FEATURE_SIZE}차원)")
    } else {
        format!("기본 멀티-핫({NUM_BALLS}차원)")
    };
    println!(
        "[환경 설정] 순수 Rust CPU 환경에서 멀티 타임스텝 LSTM(hidden={HIDDEN_SIZE}, seq_len={}, features={feature_mode}, lr={}, dropout={}, weight_decay={}, grad_clip={}, lr_patience={}) 학습을 실행합니다.",
        cfg.seq_len, cfg.lr, cfg.dropout, cfg.weight_decay, cfg.grad_clip, cfg.lr_patience
    );
    println!("[환경 설정] 한글 폰트 스택(SVG) 설정이 적용되었습니다.");

    let dataset = prepare_dataset(&cfg.csv_path, cfg.seq_len, cfg.val_ratio, cfg.rich_features)?;
    let frequent_sums = compute_frequent_draw_sums(&dataset.y_train, FREQUENT_SUM_TOP_N);

    let mut model = LottoLstmModel::new(dataset.input_size, cfg.dropout, &mut rng);
    if let Some(load_path) = cfg.load_model_path.as_deref() {
        let (meta, weights) = load_model_file(load_path)?;
        if meta.input_size != dataset.input_size || meta.rich_features != cfg.rich_features {
            return Err(format!(
                "로드할 모델의 입력 피처 설정이 현재 실행과 다릅니다: 모델(input={}, rich={}) vs 현재(input={}, rich={})",
                meta.input_size, meta.rich_features, dataset.input_size, cfg.rich_features
            )
            .into());
        }
        model.restore(&weights);
        println!(
            "[모델 로드] '{load_path}'에서 기존 가중치를 불러와 추가 학습합니다 (저장 당시 최신 회차: {}회).",
            meta.latest_round
        );
    }
    model.summary(dataset.seq_len);

    let history = fit_model(
        &mut model,
        &dataset,
        cfg.epochs,
        cfg.batch_size,
        cfg.patience,
        cfg.lr,
        cfg.weight_decay,
        cfg.grad_clip,
        cfg.lr_patience,
        true,
        &mut rng,
    );

    if let Some(save_path) = cfg.save_model_path.as_deref() {
        let latest_round = dataset.rows.last().map_or(0, |r| r.round);
        let meta = ModelMetadata {
            input_size: dataset.input_size,
            hidden_size: HIDDEN_SIZE,
            output_size: NUM_BALLS,
            seq_len: dataset.seq_len,
            rich_features: cfg.rich_features,
            latest_round,
        };
        save_model_file(save_path, &meta, &model.snapshot())?;
        println!(
            "[모델 저장] 최적 가중치 및 메타데이터를 '{save_path}'에 저장했습니다 (최신 회차: {latest_round}회)."
        );
    }

    println!(
        "[비교 기준] 균등 무작위 TOP 6 기대값: {:.3}개/회차 ({:.2}%)",
        RANDOM_TOP6_HIT_RATE * DRAW_COUNT as f64,
        RANDOM_TOP6_HIT_RATE * 100.0,
    );
    if !dataset.x_val.is_empty() {
        if let Some(freq_base) =
            evaluate_causal_frequency_baseline(&dataset.y_train, &dataset.y_val)
        {
            println!(
                "[비교 기준] 전체 빈도 TOP 6: 평균 적중 {:.3}개/회차, 적중률 {:.2}% (BCE loss {:.4})",
                freq_base.hit_rate * DRAW_COUNT as f32,
                freq_base.hit_rate * 100.0,
                freq_base.loss,
            );
        }
        if let Some(ma_base) =
            evaluate_causal_moving_avg_baseline(&dataset.y_train, &dataset.y_val, cfg.ma_window)
        {
            println!(
                "[비교 기준] 최근 {}회 이동평균 TOP 6: 평균 적중 {:.3}개/회차, 적중률 {:.2}% (BCE loss {:.4})",
                cfg.ma_window,
                ma_base.hit_rate * DRAW_COUNT as f32,
                ma_base.hit_rate * 100.0,
                ma_base.loss,
            );
        }

        // 두 무작위 합계 기준이 같은 조합 분포를 쓰므로 한 번만 계산해 공유한다.
        let sum_combination_counts = six_number_combination_counts_by_sum();
        let (val_loss, top6_hit_rate) = model.evaluate(&dataset.x_val, &dataset.y_val);
        println!(
            "[검증 TOP 6] 평균 적중 {:.3}개/회차, 적중률 {:.2}% (BCE loss {:.4})",
            top6_hit_rate * DRAW_COUNT as f32,
            top6_hit_rate * 100.0,
            val_loss,
        );
        if let Some((matches, rounds, accuracy)) =
            evaluate_top6_sum_accuracy(&model, &dataset.x_val, &dataset.y_val)
        {
            let baseline = random_sum_match_baseline(&dataset.y_val, &sum_combination_counts)
                .unwrap_or(0.0);
            println!(
                "[검증 1등 합계 정확도] 실제 합계와 정확히 일치: {matches}/{rounds}회 ({:.2}%), 무작위 기준 {:.4}%",
                accuracy * 100.0,
                baseline * 100.0,
            );
        }
        if let Some(frequent_sum_rate) =
            evaluate_top6_frequent_sum_rate(&model, &dataset.x_val, &frequent_sums)
        {
            println!(
                "[검증 빈출 합계 부합률] TOP 6 합계가 훈련 빈출 상위 합계 {frequent_sums:?} 중 하나: {:.2}% (무작위 기준 {:.2}%)",
                frequent_sum_rate * 100.0,
                random_frequent_sum_baseline(&sum_combination_counts, &frequent_sums) * 100.0,
            );
        }
        if let Some((avg_hits, hit_rate, sum_accuracy, frequent_sum_rate)) =
            evaluate_weighted_five_sets(
                &model,
                &dataset.x_val,
                &dataset.y_val,
                &frequent_sums,
                cfg.recommend_sets,
                cfg.temperature,
            )
        {
            println!(
                "[검증 가중치 추천 {}세트] 번호 평균 적중 {:.3}개 ({:.2}%), 실제 합계 일치율 {:.2}%, 빈출 합계 부합률 {:.2}% (무작위 빈출 합계 기준 {:.2}%)",
                cfg.recommend_sets,
                avg_hits,
                hit_rate * 100.0,
                sum_accuracy * 100.0,
                frequent_sum_rate * 100.0,
                random_frequent_sum_baseline(&sum_combination_counts, &frequent_sums) * 100.0,
            );
        }
    } else {
        println!("[검증 성능] 검증 데이터가 없어 TOP 6 및 추천 세트 성능을 계산하지 않았습니다.");
    }

    if cfg.cv_folds >= 2 {
        run_walk_forward_cv(cfg, &dataset, cfg.seed, &mut rng);
    }

    if let Err(e) = plot_history(&history, &cfg.svg_path) {
        eprintln!("그래프 저장 중 오류 발생: {e}");
    }

    print_predictions(
        &model,
        &dataset.rows,
        &dataset.encoded_rows,
        dataset.seq_len,
        &frequent_sums,
        cfg,
        &mut rng,
    );

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;
    use rand::rngs::StdRng;

    /// 45차원 멀티-핫(또는 확률) 벡터를 임계값 0.5 이상의 오름차순 번호 리스트로 역변환한다.
    fn ohbin_to_numbers(ohbin: &[f32; NUM_BALLS]) -> Vec<usize> {
        ohbin
            .iter()
            .enumerate()
            .filter_map(|(idx, &val)| (val >= 0.5).then_some(idx + 1))
            .collect()
    }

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
    fn multi_timestep_dataset_builds_sliding_windows() {
        let rows: Vec<LottoRow> = (1..=10)
            .map(|round| LottoRow {
                round,
                numbers: [1, 2, 3, 4, 5, round as u8 + 5],
                bonus: Some(45),
            })
            .collect();

        let ds = build_dataset_from_rows(rows, 3, 0.2, false).expect("dataset ok");
        assert_eq!(ds.seq_len, 3);
        assert_eq!(ds.input_size, NUM_BALLS);
        assert_eq!(ds.x_train.len() + ds.x_val.len(), 7);
        assert_eq!(ds.skipped_non_contiguous, 0);
        assert!(ds.x_train.iter().all(|seq| seq.len() == 3));
        assert!(ds.x_val.iter().all(|seq| seq.len() == 3));
        assert_eq!(ohbin_to_numbers(&ds.y_train[0]), vec![1, 2, 3, 4, 5, 9]);
    }

    #[test]
    fn multi_timestep_dataset_skips_non_contiguous_windows() {
        // 1,2,3,4는 연속(윈도우 2개: [1,2]->3, [2,3]->4), 10,11,12는 연속(윈도우 1개: [10,11]->12)
        let rounds = [1, 2, 3, 4, 10, 11, 12];
        let rows: Vec<LottoRow> = rounds
            .into_iter()
            .map(|round| LottoRow {
                round,
                numbers: [1, 2, 3, 4, 5, (round + 6) as u8],
                bonus: None,
            })
            .collect();

        let ds = build_dataset_from_rows(rows, 2, 0.0, false).expect("dataset ok");
        assert_eq!(ds.x_train.len(), 3);
        assert_eq!(ds.skipped_non_contiguous, 2);
        assert_eq!(ohbin_to_numbers(&ds.y_train[2]), vec![1, 2, 3, 4, 5, 18]);
    }

    #[test]
    fn weighted_sampling_handles_nan_without_panicking() {
        let mut probs = [0.2_f32; NUM_BALLS];
        probs[0] = f32::NAN;
        probs[1] = f32::INFINITY;
        probs[2] = f32::NEG_INFINITY;

        let sampled = sample_numbers_from_probability(
            &probs,
            6,
            SamplingMethod::Weighted,
            f64::NAN,
            &mut StdRng::seed_from_u64(7),
        );
        assert_eq!(sampled.len(), 6);
        for w in sampled.windows(2) {
            assert!(w[0] < w[1]);
        }
        assert!(sampled.iter().all(|&n| (1..=45).contains(&n)));
    }

    #[test]
    fn lstm_bptt_matches_finite_difference() {
        let mut rng = StdRng::seed_from_u64(7);
        let mut model = LottoLstmModel::new(NUM_BALLS, 0.0, &mut rng);
        let x_seq = vec![
            numbers_to_ohbin(&[1, 5, 12, 23, 34, 45]).to_vec(),
            numbers_to_ohbin(&[2, 7, 15, 21, 30, 44]).to_vec(),
            numbers_to_ohbin(&[4, 10, 18, 25, 36, 42]).to_vec(),
        ];
        let y = numbers_to_ohbin(&[3, 9, 17, 28, 33, 41]);

        model.zero_grad();
        let cache = model.forward::<StdRng>(&x_seq, None);
        model.backward(&cache, &y, 1.0 / NUM_BALLS as f32);

        let eps = 1e-3_f32;
        let check_grad = |m: &mut LottoLstmModel,
                          get: fn(&mut LottoLstmModel) -> &mut ParamTensor,
                          idx: usize,
                          label: &str| {
            let analytic = get(m).grad[idx];
            let orig = get(m).data[idx];

            get(m).data[idx] = orig + eps;
            let (loss_plus, _) = bce_and_hits(&m.predict(&x_seq), &y);

            get(m).data[idx] = orig - eps;
            let (loss_minus, _) = bce_and_hits(&m.predict(&x_seq), &y);

            get(m).data[idx] = orig;

            let numeric = ((loss_plus - loss_minus) / (2.0 * eps as f64 * NUM_BALLS as f64)) as f32;
            let diff = (analytic - numeric).abs();
            assert!(
                diff < 1e-3,
                "gradient mismatch for {label}[{idx}]: analytic={analytic}, numeric={numeric}, diff={diff}"
            );
        };

        check_grad(&mut model, |m| &mut m.dense_w, 0, "dense_w");
        check_grad(&mut model, |m| &mut m.dense_b, 5, "dense_b");
        check_grad(&mut model, |m| &mut m.gate_i.w, 0, "gate_i.w");
        check_grad(&mut model, |m| &mut m.gate_g.w, 4, "gate_g.w");
        check_grad(&mut model, |m| &mut m.gate_f.u, 11, "gate_f.u");
        check_grad(&mut model, |m| &mut m.gate_o.u, 23, "gate_o.u");
        check_grad(&mut model, |m| &mut m.gate_f.b, 2, "gate_f.b");
        check_grad(&mut model, |m| &mut m.gate_o.b, 3, "gate_o.b");
    }

    #[test]
    fn top_k_indices_breaks_ties_by_smaller_index() {
        let mut probs = [0.1_f32; NUM_BALLS];
        probs[10] = 0.5;
        probs[2] = 0.5;
        probs[40] = 0.9;
        assert_eq!(top_k_indices(&probs, 3), vec![40, 2, 10]);
    }

    #[test]
    fn escape_svg_text_escapes_xml_special_chars() {
        assert_eq!(
            escape_svg_text("Loss <val> & \"train\" '1'"),
            "Loss &lt;val&gt; &amp; &quot;train&quot; &#39;1&#39;"
        );
    }

    #[test]
    fn prepare_dataset_deduplicates_and_sorts_rounds() {
        let path = std::env::temp_dir()
            .join(format!("lotto_dedup_test_{}.csv", std::process::id()))
            .to_string_lossy()
            .into_owned();

        let csv_body = "\
회차,1등번호,2등번호,3등번호,4등번호,5등번호,6등번호
3,1,2,3,4,5,6
1,10,11,12,13,14,15
2,20,21,22,23,24,25
2,21,22,23,24,25,26
";
        std::fs::write(&path, csv_body).expect("write temp csv");
        let ds = prepare_dataset(&path, 1, 0.0, false).expect("prepare dataset");
        let _ = std::fs::remove_file(&path);

        assert_eq!(ds.rows.len(), 3);
        let rounds: Vec<u32> = ds.rows.iter().map(|r| r.round).collect();
        assert_eq!(rounds, vec![1, 2, 3]);
        assert_eq!(ds.rows[1].numbers, [21, 22, 23, 24, 25, 26]);
    }

    #[test]
    fn adam_step_applies_decoupled_weight_decay() {
        let mut tensor = ParamTensor::zeros(1);
        tensor.data[0] = 2.0;
        tensor.adam_step(0.1, 0.9, 0.999, 1e-7, 0.5, 1);
        // grad == 0이므로 weight decay만 적용: 2.0 * (1.0 - 0.1 * 0.5) = 1.9
        assert!((tensor.data[0] - 1.9).abs() < 1e-6);
    }

    #[test]
    fn rich_features_encode_expected_dimension_and_stats() {
        let rows = vec![
            LottoRow {
                round: 1,
                numbers: [1, 2, 3, 23, 24, 45],
                bonus: Some(45),
            },
            LottoRow {
                round: 2,
                numbers: [4, 5, 6, 7, 8, 9],
                bonus: None,
            },
        ];
        let (dim, encoded) = encode_rows(&rows, true);
        assert_eq!(dim, RICH_FEATURE_SIZE);
        assert_eq!(encoded.len(), 2);
        assert_eq!(encoded[0].len(), RICH_FEATURE_SIZE);
        // 1회차에 나온 1번의 gap은 0, 2회차에 미출현한 1번의 gap은 1/30
        assert_eq!(encoded[0][NUM_BALLS], 0.0);
        assert!((encoded[1][NUM_BALLS] - 1.0 / 30.0).abs() < 1e-6);
        // 1회차 홀수 4개(1,3,23,45), 고번호 3개(23,24,45), 합계 98, 보너스 45
        let base = NUM_BALLS * 2;
        assert!((encoded[0][base] - 4.0 / 6.0).abs() < 1e-6);
        assert!((encoded[0][base + 1] - 3.0 / 6.0).abs() < 1e-6);
        assert!((encoded[0][base + 2] - 98.0 / 255.0).abs() < 1e-6);
        assert!((encoded[0][base + 3] - 1.0).abs() < 1e-6);
        assert_eq!(encoded[1][base + 3], 0.0);
    }

    #[test]
    fn causal_baselines_return_valid_metrics() {
        let y_train = vec![
            numbers_to_ohbin(&[1, 2, 3, 4, 5, 6]),
            numbers_to_ohbin(&[1, 2, 3, 10, 11, 12]),
            numbers_to_ohbin(&[1, 2, 3, 20, 21, 22]),
        ];
        let y_val = vec![
            numbers_to_ohbin(&[1, 2, 3, 30, 31, 32]),
            numbers_to_ohbin(&[1, 2, 3, 40, 41, 42]),
        ];

        let freq = evaluate_causal_frequency_baseline(&y_train, &y_val).expect("freq metrics");
        let ma = evaluate_causal_moving_avg_baseline(&y_train, &y_val, 2).expect("ma metrics");
        assert!(freq.loss.is_finite() && freq.loss > 0.0);
        assert!(ma.loss.is_finite() && ma.loss > 0.0);
        assert!((freq.hit_rate - 0.5).abs() < 1e-6);
        assert!((ma.hit_rate - 0.5).abs() < 1e-6);
    }

    #[test]
    fn model_save_and_load_round_trip() {
        let path = std::env::temp_dir()
            .join(format!("lotto_model_test_{}.bin", std::process::id()))
            .to_string_lossy()
            .into_owned();

        let mut rng = StdRng::seed_from_u64(123);
        let original = LottoLstmModel::new(NUM_BALLS, 0.2, &mut rng);
        let meta = ModelMetadata {
            input_size: NUM_BALLS,
            hidden_size: HIDDEN_SIZE,
            output_size: NUM_BALLS,
            seq_len: 3,
            rich_features: false,
            latest_round: 1255,
        };
        save_model_file(&path, &meta, &original.snapshot()).expect("save model");
        let (loaded_meta, loaded_weights) = load_model_file(&path).expect("load model");
        let _ = fs::remove_file(&path);

        assert_eq!(loaded_meta.input_size, NUM_BALLS);
        assert_eq!(loaded_meta.seq_len, 3);
        assert!(!loaded_meta.rich_features);
        assert_eq!(loaded_meta.latest_round, 1255);

        let mut restored = LottoLstmModel::new(NUM_BALLS, 0.0, &mut rng);
        restored.restore(&loaded_weights);
        let sample = vec![numbers_to_ohbin(&[1, 2, 3, 4, 5, 6]).to_vec(); 3];
        assert_eq!(original.predict(&sample), restored.predict(&sample));
    }

    #[test]
    fn clip_gradients_scales_norm_to_max() {
        let mut rng = StdRng::seed_from_u64(1);
        let mut model = LottoLstmModel::new(NUM_BALLS, 0.0, &mut rng);
        model.dense_b.grad[0] = 3.0;
        model.dense_b.grad[1] = 4.0;
        let orig_norm = model.clip_gradients(2.5);
        assert!((orig_norm - 5.0).abs() < 1e-5);
        assert!((model.dense_b.grad[0] - 1.5).abs() < 1e-5);
        assert!((model.dense_b.grad[1] - 2.0).abs() < 1e-5);
    }

    #[test]
    fn compute_frequent_draw_sums_ranks_by_frequency_then_sum() {
        let ys = vec![
            numbers_to_ohbin(&[1, 2, 3, 4, 5, 6]),  // sum 21
            numbers_to_ohbin(&[1, 2, 3, 4, 5, 6]),  // sum 21 (2회)
            numbers_to_ohbin(&[2, 3, 4, 5, 6, 7]),  // sum 27 (1회)
            numbers_to_ohbin(&[3, 4, 5, 6, 7, 8]),  // sum 33 (1회)
            numbers_to_ohbin(&[3, 4, 5, 6, 7, 8]),  // sum 33 (2회)
        ];
        assert_eq!(compute_frequent_draw_sums(&ys, 2), vec![21, 33]);
        assert_eq!(compute_frequent_draw_sums(&ys, 3), vec![21, 27, 33]);
    }
}
