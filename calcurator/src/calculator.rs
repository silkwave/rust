const MAX_INPUT_DIGITS: usize = 15;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Operator {
    Add,
    Subtract,
    Multiply,
    Divide,
}

impl Operator {
    /// 화면에 표시된 연산자 기호를 내부 연산자로 변환합니다.
    pub(crate) fn from_button(label: &str) -> Option<Self> {
        match label {
            "+" => Some(Self::Add),
            "−" => Some(Self::Subtract),
            "×" => Some(Self::Multiply),
            "÷" => Some(Self::Divide),
            _ => None,
        }
    }

    fn apply(self, left: f64, right: f64) -> Option<f64> {
        let result = match self {
            Self::Add => left + right,
            Self::Subtract => left - right,
            Self::Multiply => left * right,
            Self::Divide if right == 0.0 => return None,
            Self::Divide => left / right,
        };
        // 무한대나 NaN이 화면에 남지 않도록 유한한 결과만 반환합니다.
        result.is_finite().then_some(result)
    }
}

#[derive(Default)]
pub(crate) struct Calculator {
    /// 현재 입력값 또는 계산 결과를 문자열로 보관합니다.
    pub(crate) display: String,
    /// 다음 연산에 사용할 왼쪽 값입니다.
    accumulator: Option<f64>,
    /// 아직 계산하지 않은 연산자입니다.
    pub(crate) pending_operator: Option<Operator>,
    /// 등호를 다시 눌렀을 때 반복할 연산자와 오른쪽 값입니다.
    repeat_operation: Option<(Operator, f64)>,
    /// 다음 숫자 입력이 현재 표시값을 대체해야 하는지 나타냅니다.
    pub(crate) starts_new_number: bool,
    just_calculated: bool,
    error: bool,
}

impl Calculator {
    fn value(&self) -> f64 {
        self.display.parse().unwrap_or(0.0)
    }

    fn reset_state(&mut self) {
        self.accumulator = None;
        self.pending_operator = None;
        self.repeat_operation = None;
        self.starts_new_number = false;
        self.just_calculated = false;
        self.error = false;
    }

    fn set_result(&mut self, result: Option<f64>) -> bool {
        let Some(result) = result else {
            self.show_error();
            return false;
        };
        self.display = Self::number_string(result);
        true
    }

    fn enter_digit(&mut self, digit: &str) {
        self.begin_new_number_if_needed();
        let digit_count = self
            .display
            .chars()
            .filter(|ch| ch.is_ascii_digit())
            .count();
        if digit != "." && digit_count >= MAX_INPUT_DIGITS {
            return;
        }
        if self.display == "0" && digit != "." {
            self.display.clear();
        }
        if digit == "." {
            if self.display.contains('.') {
                return;
            }
            if self.display.is_empty() {
                self.display.push('0');
            }
        }
        self.display.push_str(digit);
    }

    fn enter_operator(&mut self, operator: Operator) {
        let current = self.value();
        // 연산자가 연속 입력되면 이전 계산을 먼저 처리해 왼쪽부터 계산합니다.
        if let (Some(left), Some(previous)) = (self.accumulator, self.pending_operator) {
            if !self.starts_new_number && !self.set_result(previous.apply(left, current)) {
                return;
            }
        }
        self.accumulator = Some(self.value());
        self.pending_operator = Some(operator);
        self.starts_new_number = true;
        self.just_calculated = false;
    }

    fn equals(&mut self) {
        // 대기 중인 연산이 없으면 직전 연산을 반복합니다 (예: 5 + 2 = =).
        let operation = match (self.accumulator, self.pending_operator) {
            (Some(left), Some(operator)) => Some((operator, self.value(), left)),
            _ => self
                .repeat_operation
                .map(|(operator, right)| (operator, right, self.value())),
        };
        let Some((operator, right, left)) = operation else {
            return;
        };
        if !self.set_result(operator.apply(left, right)) {
            return;
        }
        self.repeat_operation = Some((operator, right));
        self.accumulator = None;
        self.pending_operator = None;
        self.starts_new_number = true;
        self.just_calculated = true;
    }

    fn percent(&mut self) {
        let current = self.value();
        // 덧셈·뺄셈 중에는 기준값의 비율로, 그 외에는 입력값 자체의 비율로 봅니다.
        let value = match (self.accumulator, self.pending_operator) {
            (Some(left), Some(Operator::Add | Operator::Subtract)) => left * current / 100.0,
            _ => current / 100.0,
        };
        if !self.set_result(value.is_finite().then_some(value)) {
            return;
        }
        self.starts_new_number = false;
    }

    fn toggle_sign(&mut self) {
        if self.value() == 0.0 {
            return;
        }
        self.set_result(Some(-self.value()));
    }

    fn clear(&mut self) {
        self.reset_state();
        self.display.clear();
    }

    fn clear_entry(&mut self) {
        self.display.clear();
        self.starts_new_number = false;
        self.just_calculated = false;
    }

    pub(crate) fn backspace(&mut self) {
        if self.error {
            self.clear();
            return;
        }
        if self.just_calculated {
            return;
        }
        if self.starts_new_number {
            self.accumulator = None;
            self.pending_operator = None;
            self.starts_new_number = false;
            self.display.clear();
            self.repeat_operation = None;
            return;
        }
        self.display.pop();
        if self.display.is_empty() || self.display == "-" {
            self.display = "0".to_owned();
        }
        self.repeat_operation = None;
    }

    fn begin_new_number_if_needed(&mut self) {
        if self.starts_new_number || self.just_calculated {
            self.display.clear();
            self.starts_new_number = false;
            self.just_calculated = false;
        }
    }

    fn show_error(&mut self) {
        self.reset_state();
        self.display = "Error".to_owned();
        self.starts_new_number = true;
        self.error = true;
    }

    fn number_string(value: f64) -> String {
        if value == 0.0 {
            return "0".to_owned();
        }
        let rounded: f64 = format!("{value:.15e}").parse().unwrap_or(value);
        rounded.to_string()
    }

    pub(crate) fn formatted_display(&self) -> String {
        if self.error {
            return "Error".to_owned();
        }
        let raw = if self.display.is_empty() {
            "0"
        } else {
            &self.display
        };
        // 화면에만 천 단위 구분 쉼표와 수학용 마이너스 기호를 적용합니다.
        let (sign, unsigned) = raw.strip_prefix('-').map_or(("", raw), |v| ("−", v));
        let (mantissa, exponent) = unsigned.split_once(['e', 'E']).unwrap_or((unsigned, ""));
        let (integer, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        let mut grouped = String::with_capacity(raw.len() + raw.len() / 3);
        let digit_count = integer.chars().count();
        for (index, ch) in integer.chars().enumerate() {
            if index > 0 && (digit_count - index) % 3 == 0 {
                grouped.push(',');
            }
            grouped.push(ch);
        }
        if mantissa.contains('.') {
            grouped.push('.');
            grouped.push_str(fraction);
        }
        if !exponent.is_empty() {
            grouped.push('e');
            grouped.push_str(&exponent.replace('-', "−"));
        }
        format!("{sign}{grouped}")
    }

    pub(crate) fn press(&mut self, label: &str) {
        let is_digit = (label.len() == 1 && label.as_bytes()[0].is_ascii_digit()) || label == ".";
        if is_digit {
            if self.error {
                self.clear();
            }
            self.enter_digit(label);
        } else if self.error {
            return;
        } else if let Some(operator) = Operator::from_button(label) {
            self.enter_operator(operator);
        } else {
            match label {
                "=" => self.equals(),
                "AC" => self.clear(),
                "C" => self.clear_entry(),
                "+/−" => self.toggle_sign(),
                "%" => self.percent(),
                _ => return,
            }
        }
        if label != "=" {
            self.repeat_operation = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Calculator, MAX_INPUT_DIGITS};

    fn press_sequence(labels: &[&str]) -> Calculator {
        let mut calculator = Calculator::default();
        for label in labels {
            calculator.press(label);
        }
        calculator
    }

    #[test]
    fn chained_operations_are_evaluated_left_to_right() {
        let calculator = press_sequence(&["2", "+", "3", "×", "4", "="]);
        assert_eq!(calculator.display, "20");
    }

    #[test]
    fn equals_repeats_the_last_operation() {
        let calculator = press_sequence(&["5", "+", "2", "=", "="]);
        assert_eq!(calculator.display, "9");
    }

    #[test]
    fn division_by_zero_shows_error_and_next_digit_recovers() {
        let mut calculator = press_sequence(&["8", "÷", "0", "="]);
        assert_eq!(calculator.display, "Error");
        assert_eq!(calculator.formatted_display(), "Error");
        calculator.press("4");
        assert_eq!(calculator.display, "4");
    }

    #[test]
    fn percent_uses_accumulator_for_addition_and_subtraction() {
        let calculator = press_sequence(&["2", "0", "0", "+", "1", "0", "%", "="]);
        assert_eq!(calculator.display, "220");
    }

    #[test]
    fn display_groups_integer_digits_and_preserves_fraction() {
        let calculator = press_sequence(&["1", "2", "3", "4", ".", "5"]);
        assert_eq!(calculator.formatted_display(), "1,234.5");
    }

    #[test]
    fn floating_point_artifacts_are_removed() {
        let calculator = press_sequence(&["0", ".", "1", "+", "0", ".", "2", "="]);
        assert_eq!(calculator.display, "0.3");
    }

    #[test]
    fn clear_entry_keeps_pending_operation() {
        let calculator = press_sequence(&["5", "+", "2", "C", "3", "="]);
        assert_eq!(calculator.display, "8");
    }

    #[test]
    fn backspace_deletes_digit_and_cancels_pending_operator() {
        let mut calculator = press_sequence(&["1", "2", "3"]);
        calculator.backspace();
        assert_eq!(calculator.display, "12");

        let mut calculator = press_sequence(&["5", "+"]);
        calculator.backspace();
        calculator.press("3");
        calculator.press("=");
        assert_eq!(calculator.display, "3");
    }

    #[test]
    fn formatted_display_replaces_exponent_minus() {
        let calculator = Calculator {
            display: "1.5e-7".to_owned(),
            ..Default::default()
        };
        assert_eq!(calculator.formatted_display(), "1.5e−7");
    }

    #[test]
    fn input_digits_are_limited() {
        let calculator = press_sequence(&["9"; 20]);
        assert_eq!(calculator.display.chars().count(), MAX_INPUT_DIGITS);
    }
}
