//! 모델 메타데이터와 유한한 가중치 텐서를 바이너리 파일로 저장·복원합니다.

use std::error::Error;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::sync::atomic::{AtomicU64, Ordering};

use super::{HIDDEN_SIZE, MODEL_FORMAT_VERSION, MODEL_MAGIC, NUM_BALLS, RICH_FEATURE_SIZE};

pub(super) type GateSnapshot = (Vec<f32>, Vec<f32>, Vec<f32>);

pub(super) struct ModelMetadata {
    pub(super) input_size: usize,
    pub(super) hidden_size: usize,
    pub(super) output_size: usize,
    pub(super) seq_len: usize,
    pub(super) rich_features: bool,
    pub(super) latest_round: u32,
}

pub(super) struct ModelWeights {
    pub(super) gates: [GateSnapshot; 4],
    pub(super) dense_w: Vec<f32>,
    pub(super) dense_b: Vec<f32>,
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

fn write_gate(writer: &mut impl Write, gate: &GateSnapshot) -> std::io::Result<()> {
    write_f32_slice(writer, &gate.0)?;
    write_f32_slice(writer, &gate.1)?;
    write_f32_slice(writer, &gate.2)
}

fn read_u32_le(reader: &mut impl Read) -> std::io::Result<u32> {
    let mut buf = [0_u8; 4];
    reader.read_exact(&mut buf)?;
    Ok(u32::from_le_bytes(buf))
}

fn read_f32_vec(
    reader: &mut impl Read,
    expected_len: usize,
    label: &str,
) -> std::io::Result<Vec<f32>> {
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

fn unique_tmp_path(path: &str) -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{path}.{}.{id}.tmp", std::process::id())
}

pub(super) fn save_model_file(
    path: &str,
    meta: &ModelMetadata,
    weights: &ModelWeights,
) -> Result<(), Box<dyn Error>> {
    // 파일 순서는 매직값, 버전, 메타데이터, 네 게이트, Dense 가중치로 고정한다.
    let tmp_path = unique_tmp_path(path);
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

        for gate in &weights.gates {
            write_gate(&mut writer, gate)?;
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

pub(super) fn load_model_file(path: &str) -> Result<(ModelMetadata, ModelWeights), Box<dyn Error>> {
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
    let read_gate = |name: &str| -> Result<GateSnapshot, Box<dyn Error>> {
        let w = read_f32_vec(&mut reader, w_len, &format!("{name}.w"))?;
        let u = read_f32_vec(&mut reader, u_len, &format!("{name}.u"))?;
        let b = read_f32_vec(&mut reader, b_len, &format!("{name}.b"))?;
        Ok((w, u, b))
    };

    // 이 순서는 모델의 input, forget, candidate, output 게이트와 일치해야 한다.
    let gates: [GateSnapshot; 4] = ["gate_i", "gate_f", "gate_g", "gate_o"]
        .into_iter()
        .map(read_gate)
        .collect::<Result<Vec<_>, _>>()?
        .try_into()
        .map_err(|_| std::io::Error::other("모델 게이트 가중치 수가 올바르지 않습니다."))?;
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
            gates,
            dense_w,
            dense_b,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_and_load_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "lotto_model_io_test_{}_{}.bin",
            std::process::id(),
            unique_tmp_path("x")
        ));
        let path_str = path.to_string_lossy().to_string();
        let meta = ModelMetadata {
            input_size: NUM_BALLS,
            hidden_size: HIDDEN_SIZE,
            output_size: NUM_BALLS,
            seq_len: 3,
            rich_features: false,
            latest_round: 1255,
        };
        let weights = ModelWeights {
            gates: std::array::from_fn(|_| (
                vec![0.01_f32; HIDDEN_SIZE * NUM_BALLS],
                vec![-0.02_f32; HIDDEN_SIZE * HIDDEN_SIZE],
                vec![0.5_f32; HIDDEN_SIZE],
            )),
            dense_w: vec![0.001_f32; NUM_BALLS * HIDDEN_SIZE],
            dense_b: vec![0.0_f32; NUM_BALLS],
        };

        save_model_file(&path_str, &meta, &weights).unwrap();
        let (loaded_meta, loaded_weights) = load_model_file(&path_str).unwrap();
        assert_eq!(loaded_meta.seq_len, meta.seq_len);
        assert_eq!(loaded_meta.latest_round, meta.latest_round);
        assert_eq!(loaded_meta.rich_features, meta.rich_features);
        assert_eq!(loaded_weights.gates[0].0, weights.gates[0].0);
        assert_eq!(loaded_weights.gates[3].2, weights.gates[3].2);
        assert_eq!(loaded_weights.dense_w, weights.dense_w);
        assert_eq!(loaded_weights.dense_b, weights.dense_b);
        fs::remove_file(&path).unwrap();
    }

    #[test]
    fn load_rejects_non_finite_weight() {
        let path = std::env::temp_dir().join(format!(
            "lotto_model_nan_test_{}_{}.bin",
            std::process::id(),
            unique_tmp_path("x")
        ));
        let path_str = path.to_string_lossy().to_string();
        let meta = ModelMetadata {
            input_size: NUM_BALLS,
            hidden_size: HIDDEN_SIZE,
            output_size: NUM_BALLS,
            seq_len: 1,
            rich_features: false,
            latest_round: 1,
        };
        let mut weights = ModelWeights {
            gates: std::array::from_fn(|_| (
                vec![0.01_f32; HIDDEN_SIZE * NUM_BALLS],
                vec![-0.02_f32; HIDDEN_SIZE * HIDDEN_SIZE],
                vec![0.5_f32; HIDDEN_SIZE],
            )),
            dense_w: vec![0.001_f32; NUM_BALLS * HIDDEN_SIZE],
            dense_b: vec![0.0_f32; NUM_BALLS],
        };
        weights.gates[0].0[0] = f32::NAN;
        save_model_file(&path_str, &meta, &weights).unwrap();
        assert!(load_model_file(&path_str).is_err());
        fs::remove_file(&path).unwrap();
    }
}
