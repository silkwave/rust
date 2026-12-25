use eframe::egui;
use std::fs;

// 시스템에서 한글 폰트(TTF/TTC)를 검색하여 로드합니다.
pub fn load_system_font() -> Option<Vec<u8>> {
    let paths = [
        "/usr/share/fonts/truetype/nanum/NanumGothic.ttf",
        "/usr/share/fonts/nanum/NanumGothic.ttf",
        "/usr/share/fonts/truetype/nanum/NanumMyeongjo.ttf",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Bold.ttc",
        "/usr/share/fonts/truetype/droid/DroidSansFallback.ttf",
    ];

    for path in &paths {
        if let Ok(bytes) = fs::read(path) {
            return Some(bytes);
        }
    }
    None
}

// 폰트 크기 증설 및 한글 폰트를 egui에 설정합니다.
pub fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();

    if let Some(font_bytes) = load_system_font() {
        fonts.font_data.insert(
            "korean_font".to_owned(),
            egui::FontData::from_owned(font_bytes),
        );

        // 비례 폭 폰트 및 모노스페이스 폰트에 한글 폰트를 최우선 적용
        fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .insert(0, "korean_font".to_owned());

        fonts
            .families
            .entry(egui::FontFamily::Monospace)
            .or_default()
            .insert(0, "korean_font".to_owned());
    }

    ctx.set_fonts(fonts);

    // 폰트 크기를 크게 조절하기 위한 스타일 설정
    let mut style = (*ctx.style()).clone();
    style.text_styles = [
        (egui::TextStyle::Heading, egui::FontId::new(26.0, egui::FontFamily::Proportional)),
        (egui::TextStyle::Body, egui::FontId::new(20.0, egui::FontFamily::Proportional)),
        (egui::TextStyle::Monospace, egui::FontId::new(20.0, egui::FontFamily::Monospace)),
        (egui::TextStyle::Button, egui::FontId::new(18.0, egui::FontFamily::Proportional)),
        (egui::TextStyle::Small, egui::FontId::new(14.0, egui::FontFamily::Proportional)),
    ].into();
    ctx.set_style(style);
}
