// 생성할 복잡한 객체입니다.
//
// Server는 여러 설정값을 필요로 합니다.
// 생성자 함수 하나에 모든 매개변수를 넣으면 호출부가 길어지고,
// 어떤 값이 어떤 의미인지 읽기 어려워질 수 있습니다.
//
// 이 구조체 안에서 안 쓰는 필드가 있어도 경고하지 마라!
#[allow(dead_code)]
#[derive(Debug)]
pub struct Server {
    host: String,
    port: u16,
    max_connections: u32,
}

// 빌더 구조체입니다.
//
// ServerBuilder는 Server를 만들기 전의 중간 상태를 표현합니다.
// 필수 값인 host는 String으로 바로 보관하고,
// 선택 값인 port와 max_connections는 Option으로 보관합니다.
pub struct ServerBuilder {
    host: String,
    port: Option<u16>,
    max_connections: Option<u32>,
}

impl ServerBuilder {
    // 빌더 초기화 함수입니다.
    //
    // host는 Server 생성에 반드시 필요하다고 보고 new에서 받습니다.
    // port와 max_connections는 선택 설정이므로 나중에 메서드 체이닝으로 지정합니다.
    pub fn new(host: String) -> Self {
        ServerBuilder {
            host,
            port: None,
            max_connections: None,
        }
    }

    // 포트 설정 메서드입니다.
    //
    // self를 값으로 받아 소유권을 가져오고, 수정한 뒤 다시 Self를 반환합니다.
    // 이 방식 덕분에 .port(9000).max_connections(5000)처럼 체이닝할 수 있습니다.
    pub fn port(mut self, port: u16) -> Self {
        self.port = Some(port);
        self
    }

    // 최대 연결 수 설정 메서드입니다.
    //
    // mut self를 사용하므로 기존 빌더 값을 수정한 뒤 다음 체이닝 단계로 넘깁니다.
    pub fn max_connections(mut self, max: u32) -> Self {
        self.max_connections = Some(max);
        self
    }

    // 최종 객체 조립 메서드입니다.
    //
    // build는 빌더를 소비하고 Server를 반환합니다.
    // 한 번 build한 뒤 같은 빌더를 다시 쓰지 못하게 하므로,
    // 잘못된 재사용을 컴파일 단계에서 막을 수 있습니다.
    pub fn build(self) -> Server {
        Server {
            host: self.host,
            // 사용자가 port를 지정하지 않았다면 기본값 8080을 사용합니다.
            port: self.port.unwrap_or(8080),
            // 사용자가 최대 연결 수를 지정하지 않았다면 기본값 1000을 사용합니다.
            max_connections: self.max_connections.unwrap_or(1000),
        }
    }
}

fn main() {


    // 4. 빌더 패턴 (Builder Pattern)
    //
    // 목적:
    // - 필드가 많은 객체를 읽기 쉬운 방식으로 생성합니다.
    // - 선택 값에 기본값을 제공할 수 있습니다.
    // - 생성 과정과 최종 객체 표현을 분리합니다.

    // 메서드 체이닝을 통한 객체 생성
    // 호출부만 보아도 host, port, max_connections가 어떤 값으로 설정되는지 명확합니다.
    let server = ServerBuilder::new("127.0.0.1".to_string())
        .port(9000)
        .max_connections(5000)
        .build();

    println!("서버 설정 완료: {:?}", server);
}
