use eframe::egui;
use rfd::FileDialog;
use std::fs;
use crate::file_op::OpenFile;
use crate::font::setup_fonts;

// 애플리케이션 상태를 관리하는 구조체
pub struct GeditApp {
    pub files: Vec<OpenFile>,
    pub selected_index: Option<usize>,
}

impl GeditApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        // 한글 폰트 및 글자 크기 세팅
        setup_fonts(&cc.egui_ctx);

        // 기본적으로 빈 문서 하나를 열어둔 상태로 시작합니다.
        let default_file = OpenFile::new_untitled(1);

        Self {
            files: vec![default_file],
            selected_index: Some(0),
        }
    }

    // 새 파일 추가
    pub fn new_file(&mut self) {
        let new_file = OpenFile::new_untitled(self.files.len() + 1);
        self.files.push(new_file);
        self.selected_index = Some(self.files.len() - 1);
    }

    // 파일 다이얼로그를 통해 파일 열기
    pub fn open_file(&mut self) {
        if let Some(path) = FileDialog::new().pick_file() {
            match fs::read_to_string(&path) {
                Ok(content) => {
                    let name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("Untitled")
                        .to_string();

                    // 이미 열려 있는 파일인지 확인
                    if let Some(pos) = self.files.iter().position(|f| f.path.as_ref() == Some(&path)) {
                        self.selected_index = Some(pos);
                    } else {
                        let open_file = OpenFile::new(name, Some(path), content);
                        self.files.push(open_file);
                        self.selected_index = Some(self.files.len() - 1);
                    }
                }
                Err(err) => {
                    eprintln!("파일을 읽는 도중 오류가 발생했습니다: {}", err);
                }
            }
        }
    }

    // 현재 선택된 파일 저장
    pub fn save_current_file(&mut self) {
        if let Some(index) = self.selected_index {
            let file = &mut self.files[index];
            if let Some(ref path) = file.path {
                // 기존 경로가 있으면 바로 저장
                if let Err(err) = fs::write(path, &file.content) {
                    eprintln!("파일 저장 실패: {}", err);
                } else {
                    file.is_dirty = false;
                }
            } else {
                // 경로가 없으면 '다른 이름으로 저장' 다이얼로그 표시
                self.save_current_file_as();
            }
        }
    }

    // 다른 이름으로 저장
    pub fn save_current_file_as(&mut self) {
        if let Some(index) = self.selected_index {
            let file = &mut self.files[index];
            let default_name = if file.name.starts_with("Untitled") {
                "document.txt"
            } else {
                &file.name
            };

            if let Some(path) = FileDialog::new()
                .set_file_name(default_name)
                .save_file()
            {
                if let Err(err) = fs::write(&path, &file.content) {
                    eprintln!("파일 저장 실패: {}", err);
                } else {
                    let name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("Untitled")
                        .to_string();
                    file.name = name;
                    file.path = Some(path);
                    file.is_dirty = false;
                }
            }
        }
    }

    // 선택된 파일 닫기
    pub fn close_file(&mut self, index: usize) {
        self.files.remove(index);
        
        // 파일 목록이 완전히 비었을 경우 새 파일 생성
        if self.files.is_empty() {
            self.new_file();
        } else {
            // 인덱스 조정
            if let Some(curr) = self.selected_index {
                if curr >= self.files.len() {
                    self.selected_index = Some(self.files.len() - 1);
                } else if curr == index {
                    self.selected_index = Some(curr.saturating_sub(1));
                }
            }
        }
    }
}

impl eframe::App for GeditApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // 다크 모드 및 세련된 비주얼 테마 설정
        let mut visuals = egui::Visuals::dark();
        visuals.window_rounding = 8.0.into();
        visuals.widgets.active.rounding = 4.0.into();
        visuals.widgets.hovered.rounding = 4.0.into();
        visuals.widgets.inactive.rounding = 4.0.into();
        ctx.set_visuals(visuals);

        // 단축키 매핑 확인
        if ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::S))) {
            self.save_current_file();
        }
        if ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::N))) {
            self.new_file();
        }
        if ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::O))) {
            self.open_file();
        }

        // 상단 툴바 및 메뉴 바
        egui::TopBottomPanel::top("top_bar").show(ctx, |ui| {
            egui::menu::bar(ui, |ui| {
                ui.menu_button("파일", |ui| {
                    if ui.button("새 파일 (Ctrl+N)").clicked() {
                        self.new_file();
                        ui.close_menu();
                    }
                    if ui.button("열기... (Ctrl+O)").clicked() {
                        self.open_file();
                        ui.close_menu();
                    }
                    if ui.button("저장 (Ctrl+S)").clicked() {
                        self.save_current_file();
                        ui.close_menu();
                    }
                    if ui.button("다른 이름으로 저장...").clicked() {
                        self.save_current_file_as();
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.button("종료").clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
            });
        });

        // 왼쪽 파일 리스트 패널
        egui::SidePanel::left("file_list_panel")
            .resizable(true)
            .default_width(200.0)
            .width_range(150.0..=400.0)
            .show(ctx, |ui| {
                ui.vertical(|ui| {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.heading("문서 목록");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("+").on_hover_text("새 파일 추가").clicked() {
                                self.new_file();
                            }
                        });
                    });
                    ui.separator();

                    egui::ScrollArea::vertical().show(ui, |ui| {
                        let mut to_close = None;

                        for (i, file) in self.files.iter().enumerate() {
                            let is_selected = Some(i) == self.selected_index;
                            
                            // 수정 여부에 따른 표시 (* 추가)
                            let display_name = if file.is_dirty {
                                format!("* {}", file.name)
                            } else {
                                file.name.clone()
                            };

                            ui.horizontal(|ui| {
                                // Selectable label을 사용하여 파일 선택
                                let label_width = ui.available_width() - 30.0;
                                let response = ui.add_sized(
                                    [label_width, 24.0],
                                    egui::SelectableLabel::new(is_selected, &display_name)
                                );

                                if response.clicked() {
                                    self.selected_index = Some(i);
                                }

                                // 우측에 개별 파일 닫기 버튼 배치
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.button("x").on_hover_text("닫기").clicked() {
                                        to_close = Some(i);
                                    }
                                });
                            });
                        }

                        if let Some(index) = to_close {
                            self.close_file(index);
                        }
                    });
                });
            });

        // 메인 에디터 영역
        egui::CentralPanel::default().show(ctx, |ui| {
            if let Some(index) = self.selected_index {
                if index < self.files.len() {
                    let file = &mut self.files[index];

                    ui.vertical(|ui| {
                        // 상단 파일 경로 표시 정보
                        ui.horizontal(|ui| {
                            let path_str = match &file.path {
                                Some(path) => path.to_string_lossy().to_string(),
                                None => "저장되지 않은 파일".to_string(),
                            };
                            ui.weak(&path_str);
                        });
                        ui.separator();

                        // 텍스트 입력 에디터 (스크롤 지원)
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                let text_style = egui::TextStyle::Monospace;
                                let text_edit = egui::TextEdit::multiline(&mut file.content)
                                    .font(text_style)
                                    .code_editor()
                                    .lock_focus(true)
                                    .desired_width(f32::INFINITY);

                                let response = ui.add(text_edit);
                                if response.changed() {
                                    file.is_dirty = true;
                                }
                            });
                    });
                }
            } else {
                ui.centered_and_justified(|ui| {
                    ui.label("선택된 파일이 없습니다. 왼쪽 목록에서 파일을 선택하거나 새 파일을 생성해 주세요.");
                });
            }
        });
    }
}
