# calculator

Rust와 `eframe`/`egui`로 만든 데스크톱 계산기 애플리케이션입니다. 어두운 테마의 모바일 스타일 계산기 UI를 제공하며, Linux WSLg 환경에서의 안정적인 실행을 위한 X11 및 `wgpu` 백엔드 설정을 포함하고 있습니다.

- 패키지명: `calculator` (`Cargo.toml`, 버전 `0.1.0`, Rust edition `2021`)
- 창 제목: `Calculator` (`src/main.rs`)

---

## 프로젝트 구조

```text
.
├── Cargo.toml          # 패키지 메타데이터 및 의존성 설정
├── Cargo.lock          # 의존성 버전 고정 파일
├── README.md           # 프로젝트 설명 및 코드 분석 문서
└── src/
    ├── main.rs         # GUI 렌더링, 반응형 레이아웃, WSLg 환경 설정, 진입점
    └── calculator.rs   # 계산 상태 머신, 연산 로직, 표시 포맷팅, 단위 테스트
```

---

## 의존성 및 실행 환경

`Cargo.toml` 기준 주요 의존성:

| 크레이트 | 버전 | 설정 | 용도 |
| :--- | :--- | :--- | :--- |
| `eframe` | `0.29.1` | `default-features = false`, features: `default_fonts`, `wgpu`, `x11`, `wayland` | GUI 프레임워크 및 윈도우/렌더링 백엔드 |
| `winit` (Linux 전용) | `0.30.13` | `default-features = false`, features: `x11` | WSLg 환경에서 X11 이벤트 루프 강제 선택 |

### 실행 및 테스트

```bash
# 실행
cargo run

# 릴리즈 빌드
cargo build --release

# 단위 테스트 실행
cargo test
```

현재 단위 테스트 실행 결과: **10개 통과, 0개 실패** (`src/calculator.rs` 내 `tests` 모듈).

---

## 코드 분석

### 1. 계산 로직 (`src/calculator.rs`)

UI와 완전히 분리된 `Operator` 열거형과 `Calculator` 구조체로 구성되어 있습니다.

#### `Operator`
- 지원 연산자: `Add`(`+`), `Subtract`(`−`), `Multiply`(`×`), `Divide`(`÷`).
- `from_button`: UI에 표시되는 유니코드 기호(`−`, `×`, `÷`)와 `+`를 내부 연산자로 변환합니다.
- `apply`: 0으로 나누기 시 `None`을 반환하고, 연산 결과가 `is_finite()`인지 검사해 `NaN`이나 무한대(`inf`)가 화면에 노출되지 않도록 합니다.

#### `Calculator` 상태 필드
- `display`: 현재 입력값 또는 계산 결과 문자열
- `accumulator`: 다음 연산에 사용할 좌측 피연산자 (`Option<f64>`)
- `pending_operator`: 아직 계산되지 않은 연산자 (`Option<Operator>`)
- `repeat_operation`: `=` 반복 입력 시 재사용할 `(Operator, f64)`
- `starts_new_number`: 다음 숫자 입력 시 기존 표시값을 비울지 여부
- `just_calculated`: 직전 동작이 `=` 계산인지 여부
- `error`: 오류(`Error`) 표시 상태 여부

#### 주요 동작 규칙
- **연속 연산(좌→우 평가)**: 연산자를 연속으로 입력하면 직전 대기 연산을 먼저 계산합니다. (`2 + 3 × 4 =` → `20`)
- **등호 반복(`=`)**: 대기 중인 연산이 없을 때 마지막 연산자와 우측 피연산자를 반복 적용합니다. (`5 + 2 = =` → `9`)
- **퍼센트(`%`)**:
  - 대기 중인 연산자가 `+` 또는 `−`이면 기준값(`accumulator`)에 대한 비율로 계산합니다. (`200 + 10 % =` → `220`)
  - 그 외의 경우 입력값 자체를 `100.0`으로 나눕니다.
- **부호 전환(`+/−`)**: 오류 상태이거나 현재 값이 `0.0`일 때는 동작하지 않으며, 그 외에는 부호를 반전합니다.
- **초기화(`AC` / `C`)**: `AC`는 전체 상태를 초기화하고, `C`는 현재 입력값만 지우고 대기 중인 연산은 유지합니다.
- **백스페이스(`backspace`)**: 마지막 자릿수를 삭제하며, 연산자 입력 직후에는 대기 연산을 취소합니다.
- **입력 제한**: 숫자 입력은 `MAX_INPUT_DIGITS`(15자리)로 제한해 `f64` 파싱 실패를 방지합니다.
- **결과 정리(`number_string`)**: `0.1 + 0.2` 같은 부동소수점 연산 오차를 15자리 지수 표기 반올림으로 제거합니다.
- **오류 처리 및 복구**: 0으로 나누기 또는 비유한 값 발생 시 `display`를 `"Error"`로 설정하고 내부 상태를 초기화하며, 다음 숫자 입력 시 자동으로 정상 상태로 복구됩니다.
- **표시 포맷팅(`formatted_display`)**:
  - 빈 문자열은 `"0"`으로 표시합니다.
  - 정수부에 천 단위 쉼표(`,`)를 삽입합니다.
  - 소수부와 지수부(`e`)를 유지하며, 부호와 지수부의 ASCII `-`를 수학용 마이너스 기호(`−`)로 바꿉니다.

#### 포함된 단위 테스트
1. `chained_operations_are_evaluated_left_to_right`: `2 + 3 × 4 =` → `"20"`
2. `equals_repeats_the_last_operation`: `5 + 2 = =` → `"9"`
3. `division_by_zero_shows_error_and_next_digit_recovers`: `8 ÷ 0 =` → `"Error"` (`formatted_display()` 포함), 이후 `4` 입력 → `"4"`
4. `percent_uses_accumulator_for_addition_and_subtraction`: `200 + 10 % =` → `"220"`
5. `display_groups_integer_digits_and_preserves_fraction`: `1234.5` → `"1,234.5"`
6. `floating_point_artifacts_are_removed`: `0.1 + 0.2 =` → `"0.3"`
7. `clear_entry_keeps_pending_operation`: `5 + 2 C 3 =` → `"8"`
8. `backspace_deletes_digit_and_cancels_pending_operator`: 자릿수 삭제 및 대기 연산 취소
9. `formatted_display_replaces_exponent_minus`: `1.5e-7` → `"1.5e−7"`
10. `input_digits_are_limited`: 20자리 입력 시 15자리로 제한

---

### 2. GUI 및 플랫폼 설정 (`src/main.rs`)

- **레이아웃 및 스타일**:
  - 다크 배경(`BLACK`), 연산자 버튼(`ORANGE`), 상단 기능 버튼(`LIGHT_GRAY`), 숫자 버튼(`DARK_GRAY`)으로 구성됩니다.
  - 기본 창 크기 `390×844`, 최소 크기 `280×500`.
  - `available_width()`와 `available_height()`를 기준으로 버튼 크기(`button_size`, 최소 `42.0`)와 간격(`gap`, `8.0`~`14.0`)을 동적으로 계산합니다.
  - `0` 버튼은 두 칸 너비(`button_size * 2.0 + gap`)로 배치됩니다.
  - `display`가 비어 있거나 `"0"`이면 `AC`, 값이 있으면 `C`로 버튼 텍스트를 바꿉니다.
  - `handle_keyboard`: 숫자, `.`, `%`, `+`, `-`, `*`, `/`, `=`, `Enter`, `Escape`/`Delete`, `Backspace` 키 입력을 처리합니다.
- **Linux WSLg 대응 (`is_wslg`, `configure_wslg`)**:
  - `WSL_DISTRO_NAME`, `WSL_INTEROP`, `WSL2_GUI_APPS_ENABLED` 중 하나가 설정되어 있고 `/mnt/wslg` 경로가 존재하면 WSLg 환경으로 판단합니다.
  - `DISPLAY` 환경 변수가 있으면 Weston/Wayland 연결 끊김 문제를 피하기 위해 X11 이벤트 루프(`with_x11()`)를 사용합니다.
  - `wgpu` 백엔드 환경 변수가 따로 지정되지 않은 경우 불필요한 GL/EGL 탐색을 줄이기 위해 `Backends::PRIMARY`만 사용합니다.

---

## 수정 완료 및 남은 개선 포인트

### 수정 완료된 버그 및 개선
1. **`formatted_display`에서 `"Error"`가 `"error"`로 표시되던 버그** (`src/calculator.rs`)
   - `self.error`일 때 `"Error"`를 조기 반환하도록 수정했고, 단위 테스트에서 `formatted_display()` 반환값도 검증하도록 보강했습니다.
2. **`selected` 판별 조건으로 인한 버튼 색상 버그** (`src/main.rs`)
   - `operator.is_some()` 조건을 추가해 `pending_operator`가 `None`이고 `starts_new_number`가 `true`일 때 `=` 버튼 및 숫자 버튼이 선택 상태로 오인되지 않도록 수정했습니다.
3. **입력 자릿수 제한, 결과 반올림, 지수부 부호 정리, `C`(현재 입력만 삭제) 구분, 백스페이스** (`src/calculator.rs`)
   - 긴 숫자 입력으로 인한 파싱 실패와 `0.1 + 0.2` 부동소수점 오차를 제거하고, `AC`/`C` 동작을 라벨에 맞게 분리했습니다.
   - 인식되지 않거나 오류 상태에서 무시되는 입력이 `repeat_operation`을 지우지 않도록 정리했습니다.
4. **키보드 입력 연결 및 테마 설정 이동** (`src/main.rs`)
   - `handle_keyboard`로 숫자/연산자/`Enter`/`Escape`/`Delete`/`Backspace` 입력을 지원합니다.
   - `ctx.set_visuals`를 `run_native` 생성 콜백으로 옮겨 매 프레임 반복 호출을 제거했습니다.

### 남은 참고 사항
   - `button_size`의 최소값 `42.0`은 최소 창 크기(`280×500`) 기준으로는 안전하지만, 더 작은 뷰포트를 허용할 경우 조정이 필요합니다.
