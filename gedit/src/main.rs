// 애플리케이션에 필요한 모듈들을 선언합니다.
mod app;      // GUI 애플리케이션 흐름 및 UI 렌더링을 담당하는 모듈
mod file_op;  // 파일 정보(OpenFile) 구조체를 관리하는 모듈
mod font;     // 시스템 한글 폰트 로드 및 글꼴 크기 세팅을 담당하는 모듈

use app::GeditApp;
use eframe::egui;

/// 애플리케이션의 진입점 (Entry Point)
fn main() -> eframe::Result<()> {
    // 네이티브 윈도우의 기본 실행 옵션을 설정합니다.
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("List Gedit - 다중 텍스트 에디터") // 창 제목 설정
            .with_inner_size([900.0, 650.0]),             // 창의 초기 가로, 세로 크기 설정
        ..Default::default()
    };

    // eframe을 통해 네이티브 데스크톱 애플리케이션을 구동합니다.
    eframe::run_native(
        "List Gedit",
        options,
        Box::new(|cc| Box::new(GeditApp::new(cc))),
    )
}
