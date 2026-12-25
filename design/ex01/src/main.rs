use std::sync::Mutex;
use std::sync::OnceLock;

// 싱글톤으로 관리할 데이터베이스 연결 정보입니다.
//
// 일반적인 애플리케이션에서는 DB 커넥션 풀, 설정 객체, 로거처럼
// 프로그램 전체에서 하나만 존재해야 하는 값을 싱글톤으로 관리합니다.
pub struct DatabaseConnection {
    // 예제를 단순하게 만들기 위해 실제 연결 객체 대신 URL 문자열만 저장합니다.
    pub url: String,
}

// 전역 싱글톤 인스턴스를 저장하는 static 변수입니다.
//
// OnceLock:
// - 값을 딱 한 번만 초기화할 수 있는 표준 라이브러리 타입입니다.
// - 여러 스레드가 동시에 접근해도 초기화가 한 번만 수행되도록 보장합니다.
//
// Mutex:
// - 싱글톤 내부 값을 수정할 수 있도록 상호 배제를 제공합니다.
// - Rust의 static 값은 기본적으로 공유 참조로 접근되므로,
//   내부 값을 바꾸려면 Mutex 같은 내부 가변성 도구가 필요합니다.
static INSTANCE: OnceLock<Mutex<DatabaseConnection>> = OnceLock::new();

impl DatabaseConnection {
    // Java의 getInstance() 메서드에 해당하는 함수입니다.
    //
    // 반환 타입이 &'static Mutex<DatabaseConnection>인 이유:
    // - INSTANCE는 프로그램이 종료될 때까지 살아 있는 static 값입니다.
    // - 따라서 이 함수가 돌려주는 참조도 프로그램 전체 수명을 가질 수 있습니다.
    pub fn get_instance() -> &'static Mutex<DatabaseConnection> {
        // get_or_init은 INSTANCE가 비어 있으면 클로저를 실행해 값을 만들고,
        // 이미 초기화되어 있으면 기존 값을 그대로 반환합니다.
        INSTANCE.get_or_init(|| {
            Mutex::new(DatabaseConnection {
                url: String::from("jdbc:postgresql://localhost:5432/mydb"),
            })
        })
    }
}

fn main() {

    // 1. 싱글톤 패턴 (Singleton)
    //
    // 목적:
    // - 어떤 타입의 인스턴스가 프로그램 전체에서 하나만 존재하도록 제한합니다.
    // - 전역 접근 지점을 제공해 여러 곳에서 같은 객체를 공유합니다.

    // 싱글톤 인스턴스 획득 및 사용
    let db = DatabaseConnection::get_instance();

    // Mutex 안의 값을 읽거나 수정하려면 lock을 획득해야 합니다.
    // unwrap은 lock 획득 실패 시 panic을 발생시킵니다.
    // 실제 서비스 코드라면 poison error를 직접 처리하는 편이 안전합니다.
    let mut guard = db.lock().unwrap();
    println!("연결된 DB: {}", guard.url);
    
    // guard는 MutexGuard이며, 이 스코프 안에서만 내부 값을 수정할 수 있습니다.
    // 스코프를 벗어나면 guard가 drop되면서 lock이 자동으로 해제됩니다.
    guard.url = String::from("jdbc:postgresql://localhost:5432/prod_db");
}
