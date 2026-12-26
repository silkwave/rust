use eframe::egui::{self, Align, Color32, FontId, Layout, RichText, Vec2};
mod calculator;
use calculator::{Calculator, Operator};

const ORANGE: Color32 = Color32::from_rgb(255, 159, 10);
const LIGHT_GRAY: Color32 = Color32::from_rgb(165, 165, 165);
const DARK_GRAY: Color32 = Color32::from_rgb(51, 51, 51);
const BLACK: Color32 = Color32::BLACK;

// 계산기 버튼을 화면에 배치할 행별 구성입니다.
const BUTTON_ROWS: [&[&str]; 5] = [
    &["AC", "+/−", "%", "÷"],
    &["7", "8", "9", "×"],
    &["4", "5", "6", "−"],
    &["1", "2", "3", "+"],
    &["0", ".", "="],
];

fn draw_key(
    ui: &mut egui::Ui,
    calculator: &mut Calculator,
    label: &str,
    row_index: usize,
    button_size: f32,
    gap: f32,
) {
    // 0 버튼은 두 칸 너비로 배치해 계산기 키패드 모양을 맞춥니다.
    let is_zero = label == "0";
    let button_width = if is_zero {
        button_size * 2.0 + gap
    } else {
        button_size
    };
    let operator = Operator::from_button(label);
    let is_operator = operator.is_some() || label == "=";
    // 연산자를 누른 뒤 다음 수를 입력하기 전까지 선택 상태를 표시합니다.
    let selected = operator.is_some()
        && operator == calculator.pending_operator
        && calculator.starts_new_number;
    let fill = if is_operator {
        if selected {
            Color32::WHITE
        } else {
            ORANGE
        }
    } else if row_index == 0 {
        LIGHT_GRAY
    } else {
        DARK_GRAY
    };
    let text_color = if (row_index == 0 && !is_operator) || selected {
        BLACK
    } else {
        Color32::WHITE
    };
    let title = if label == "AC" && !calculator.display.is_empty() && calculator.display != "0" {
        "C"
    } else {
        label
    };
    let button_size_vec = Vec2::new(button_width, button_size);
    let button = egui::Button::new(
        RichText::new(title)
            .size((button_size * 0.36).clamp(20.0, 34.0))
            .color(text_color),
    )
    .fill(fill)
    .rounding(button_size / 2.0)
    .stroke(if is_zero {
        egui::Stroke::NONE
    } else {
        egui::Stroke::new(1.0_f32, BLACK)
    })
    .min_size(button_size_vec);

    if ui.add_sized(button_size_vec, button).clicked() {
        calculator.press(label);
    }
}

fn dark_visuals() -> egui::Visuals {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = BLACK;
    visuals.panel_fill = BLACK;
    visuals.widgets.noninteractive.bg_fill = BLACK;
    visuals
}

fn handle_keyboard(ctx: &egui::Context, calculator: &mut Calculator) {
    let events = ctx.input(|input| input.events.clone());
    for event in events {
        match event {
            egui::Event::Text(text) => {
                for ch in text.chars() {
                    let label = match ch {
                        '0'..='9' | '.' | '%' | '=' => ch.to_string(),
                        '+' => "+".to_owned(),
                        '-' => "−".to_owned(),
                        '*' | 'x' | 'X' => "×".to_owned(),
                        '/' => "÷".to_owned(),
                        _ => continue,
                    };
                    calculator.press(&label);
                }
            }
            egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } if modifiers.is_none() => match key {
                egui::Key::Enter => calculator.press("="),
                egui::Key::Escape | egui::Key::Delete => calculator.press("AC"),
                egui::Key::Backspace => calculator.backspace(),
                _ => {}
            },
            _ => {}
        }
    }
}

impl eframe::App for Calculator {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        handle_keyboard(ctx, self);

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(BLACK)
                    .inner_margin(egui::Margin::symmetric(14.0, 18.0)),
            )
            .show(ctx, |ui| {
                // 창 크기에 맞춰 버튼과 간격을 계산해 화면 비율에 대응합니다.
                let width = ui.available_width();
                let height = ui.available_height();
                let column_count = BUTTON_ROWS[0].len() as f32;
                let row_count = BUTTON_ROWS.len() as f32;
                let column_gaps = column_count - 1.0;
                let row_gaps = row_count - 1.0;
                let gap = (width * 0.025).clamp(8.0, 14.0);
                let button_size = ((width - gap * column_gaps) / column_count)
                    .min((height * 0.52 - gap * row_gaps) / row_count)
                    .max(42.0);
                let keypad_height = button_size * row_count + gap * row_gaps;
                let display_height = (height - keypad_height).max(0.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(width, display_height),
                    Layout::bottom_up(Align::Max),
                    |ui| {
                        let font_size = (button_size * 0.78).clamp(30.0, 82.0);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(self.formatted_display())
                                        .font(FontId::proportional(font_size))
                                        .color(Color32::WHITE),
                                )
                                .wrap(),
                            );
                        });
                    },
                );
                ui.add_space(gap);
                for (row_index, row) in BUTTON_ROWS.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for label in *row {
                            draw_key(ui, self, label, row_index, button_size, gap);
                        }
                    });
                    if row_index != BUTTON_ROWS.len() - 1 {
                        ui.add_space(gap);
                    }
                }
            });
    }
}

#[cfg(target_os = "linux")]
fn is_wslg() -> bool {
    // WSL 환경 변수와 WSLg 마운트 경로가 함께 있을 때 WSLg로 판단합니다.
    let is_wsl = std::env::var_os("WSL_DISTRO_NAME").is_some()
        || std::env::var_os("WSL_INTEROP").is_some()
        || std::env::var_os("WSL2_GUI_APPS_ENABLED").is_some();
    is_wsl && std::path::Path::new("/mnt/wslg").exists()
}

#[cfg(target_os = "linux")]
fn configure_wslg(options: &mut eframe::NativeOptions) {
    use winit::platform::x11::EventLoopBuilderExtX11;

    if !is_wslg() {
        return;
    }

    // WSLg의 일부 Weston 환경에서 Wayland 연결이 끊기는 문제를 피해 X11을 사용합니다.
    if std::env::var_os("DISPLAY").is_some() {
        options.event_loop_builder = Some(Box::new(|builder| {
            builder.with_x11();
        }));
    }

    // GPU 장치가 없는 환경에서는 불필요한 GL/EGL 백엔드 탐색을 줄입니다.
    if eframe::wgpu::util::backend_bits_from_env().is_none() {
        options.wgpu_options.supported_backends = eframe::wgpu::Backends::PRIMARY;
    }
}

fn build_native_options() -> eframe::NativeOptions {
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([390.0, 844.0])
            .with_min_inner_size([280.0, 500.0]),
        ..Default::default()
    };

    #[cfg(target_os = "linux")]
    configure_wslg(&mut options);

    options
}

fn main() -> Result<(), eframe::Error> {
    let options = build_native_options();
    eframe::run_native(
        "Calculator",
        options,
        Box::new(|creation_context| {
            creation_context.egui_ctx.set_visuals(dark_visuals());
            Ok(Box::<Calculator>::default())
        }),
    )
}
