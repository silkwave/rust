// 1. 제품(Product) 인터페이스 정의
//
// Button 트레이트는 모든 버튼이 공통으로 제공해야 하는 동작을 정의합니다.
// 구체적인 버튼 타입이 무엇인지 몰라도 render 메서드만 있으면 사용할 수 있습니다.
pub trait Button {
    fn render(&self);
}

// 2. 구체적인 제품(Concrete Product)들
//
// WindowsButton과 MacButton은 Button 트레이트를 구현하는 실제 제품입니다.
// 각각의 타입은 같은 render 메서드를 제공하지만, 내부 동작은 다르게 만들 수 있습니다.
pub struct WindowsButton;
impl Button for WindowsButton {
    fn render(&self) {
        println!("Windows 스타일 버튼을 그립니다.");
    }
}

pub struct MacButton;
impl Button for MacButton {
    fn render(&self) {
        println!("Mac 스타일 버튼을 그립니다.");
    }
}

// 3. 팩토리(Creator) 트레이트 정의
//
// Dialog는 버튼을 직접 생성하지 않고 create_button이라는 팩토리 메서드에 생성을 위임합니다.
// 이 구조 덕분에 Dialog의 공통 로직은 유지하면서, 어떤 버튼을 만들지는 하위 타입이 결정합니다.
pub trait Dialog {
    // 팩토리 메서드입니다.
    //
    // Box<dyn Button>:
    // - 구체 타입을 컴파일 타임에 고정하지 않고 Button 트레이트를 구현한 값을 반환합니다.
    // - WindowsButton, MacButton처럼 서로 다른 크기의 타입을 같은 반환 타입으로 다룰 수 있습니다.
    // - 힙 할당과 동적 디스패치를 사용합니다.
    fn create_button(&self) -> Box<dyn Button>;

    // Creator가 제공하는 공통 처리 흐름입니다.
    // 버튼 생성은 create_button에 맡기고, 생성된 버튼의 사용 방식은 여기서 정의합니다.
    fn render_window(&self) {
        let button = self.create_button();
        button.render();
    }
}

// 4. 구체적인 팩토리(Concrete Creator)들
//
// WindowsDialog는 WindowsButton을 생성하는 팩토리입니다.
pub struct WindowsDialog;
impl Dialog for WindowsDialog {
    fn create_button(&self) -> Box<dyn Button> {
        Box::new(WindowsButton)
    }
}

// MacDialog는 MacButton을 생성하는 팩토리입니다.
// 클라이언트 코드는 Dialog 트레이트만 알면 되므로 구체적인 버튼 타입에 의존하지 않습니다.
pub struct MacDialog;
impl Dialog for MacDialog {
    fn create_button(&self) -> Box<dyn Button> {
        Box::new(MacButton)
    }
}

// 예제 2: 물류 배송 시스템
//
// Transport는 실제 배송 수단입니다.
// 클라이언트는 트럭인지 배인지 몰라도 deliver 동작만 호출하면 됩니다.
pub trait Transport {
    fn deliver(&self);
}

pub struct Truck;
impl Transport for Truck {
    fn deliver(&self) {
        println!("트럭으로 도로 배송을 진행합니다.");
    }
}

pub struct Ship;
impl Transport for Ship {
    fn deliver(&self) {
        println!("배로 해상 배송을 진행합니다.");
    }
}

// Logistics는 공통 배송 프로세스를 가지고,
// 실제 배송 수단 생성은 create_transport 팩토리 메서드에 위임합니다.
pub trait Logistics {
    fn create_transport(&self) -> Box<dyn Transport>;

    fn plan_delivery(&self) {
        println!("배송 계획을 수립합니다.");
        let transport = self.create_transport();
        transport.deliver();
    }
}

pub struct RoadLogistics;
impl Logistics for RoadLogistics {
    fn create_transport(&self) -> Box<dyn Transport> {
        Box::new(Truck)
    }
}

pub struct SeaLogistics;
impl Logistics for SeaLogistics {
    fn create_transport(&self) -> Box<dyn Transport> {
        Box::new(Ship)
    }
}

// 예제 3: 문서 내보내기 시스템
//
// Exporter는 문서를 특정 파일 형식으로 내보내는 제품 역할을 합니다.
pub trait Exporter {
    fn export(&self, title: &str);
}

pub struct PdfExporter;
impl Exporter for PdfExporter {
    fn export(&self, title: &str) {
        println!("'{title}' 문서를 PDF 파일로 내보냅니다.");
    }
}

pub struct MarkdownExporter;
impl Exporter for MarkdownExporter {
    fn export(&self, title: &str) {
        println!("'{title}' 문서를 Markdown 파일로 내보냅니다.");
    }
}

// ReportService는 보고서를 준비하는 공통 흐름을 담당합니다.
// 파일 형식별 생성 책임은 구체 서비스가 구현하는 create_exporter에 둡니다.
pub trait ReportService {
    fn create_exporter(&self) -> Box<dyn Exporter>;

    fn publish(&self, title: &str) {
        println!("보고서 내용을 검토합니다.");
        let exporter = self.create_exporter();
        exporter.export(title);
    }
}

pub struct PdfReportService;
impl ReportService for PdfReportService {
    fn create_exporter(&self) -> Box<dyn Exporter> {
        Box::new(PdfExporter)
    }
}

pub struct MarkdownReportService;
impl ReportService for MarkdownReportService {
    fn create_exporter(&self) -> Box<dyn Exporter> {
        Box::new(MarkdownExporter)
    }
}

fn main() {
    // 2. 팩토리 메서드 패턴 (Factory Method)
    //
    // 목적:
    // - 객체 생성 코드를 사용하는 쪽에서 분리합니다.
    // - 공통 흐름은 상위 트레이트에 두고, 실제 생성할 타입은 구체 팩토리가 결정합니다.
    // - 새로운 버튼 스타일을 추가해도 기존 render_window 흐름은 바꾸지 않아도 됩니다.

    // 런타임 조건에 따라 적절한 팩토리 선택
    // 현재 예제는 WindowsDialog를 직접 선택하지만, 실제 코드에서는 OS 설정이나 사용자 옵션에 따라
    // WindowsDialog 또는 MacDialog를 선택할 수 있습니다.
    let dialog: Box<dyn Dialog> = Box::new(WindowsDialog);
    dialog.render_window();

    println!();

    // 예제 2: 배송 방식 선택
    //
    // 배송 프로세스(plan_delivery)는 Logistics 트레이트에 고정되어 있습니다.
    // 다만 어떤 Transport를 만들지는 RoadLogistics, SeaLogistics가 각각 결정합니다.
    let logistics: Box<dyn Logistics> = Box::new(SeaLogistics);
    logistics.plan_delivery();

    println!();

    // 예제 3: 문서 내보내기 형식 선택
    //
    // 보고서 검토와 발행 흐름은 publish에 모아두고,
    // PDF 또는 Markdown 내보내기 객체 생성만 하위 타입에 맡깁니다.
    let report_service: Box<dyn ReportService> = Box::new(PdfReportService);
    report_service.publish("월간 매출 보고서");
}
