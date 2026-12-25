#[derive(Clone, Debug)]
pub struct Cell {
    // DNA 정보입니다.
    // String은 힙에 데이터를 저장하므로 clone하면 문자열 데이터가 새로 복제됩니다.
    pub dna: String,
    // 세포 크기입니다.
    // u32는 Copy 타입이므로 복제 비용이 매우 작습니다.
    pub size: u32,
}

impl Cell {
    // 새로운 Cell을 직접 생성하는 생성자 함수입니다.
    //
    // dna를 &str로 받아 호출부가 문자열 리터럴을 편하게 넘길 수 있게 합니다.
    // 구조체 내부에는 소유권이 있는 String으로 변환해 저장합니다.
    pub fn new(dna: &str, size: u32) -> Self {
        Self {
            dna: dna.to_string(),
            size,
        }
    }

    // Prototype 패턴의 전형적인 clone 메서드입니다.
    //
    // Rust에서는 Clone 트레이트가 이미 복제 동작을 표준화하고 있습니다.
    // 이 메서드는 self.clone()을 감싸서 "프로토타입으로부터 새 객체를 만든다"는
    // 디자인 패턴상의 의미를 명확하게 보여줍니다.
    pub fn clone_prototype(&self) -> Self {
        self.clone()
    }

    // 필요에 따라 일부 값만 바꾼 복제본을 만드는 메서드입니다.
    //
    // 원본 객체를 직접 수정하지 않고 복제본을 만든 뒤 size만 변경합니다.
    // 불변 원본을 유지하면서 변형된 객체를 만들고 싶을 때 유용합니다.
    pub fn with_size(&self, new_size: u32) -> Self {
        let mut clone = self.clone();
        clone.size = new_size;
        clone
    }
}

fn main() {
    // 5. 프로토타입 패턴 (Prototype Pattern)
    //
    // 목적:
    // - 기존 객체를 원형으로 삼아 새 객체를 생성합니다.
    // - 생성 비용이 큰 객체를 처음부터 다시 만들지 않고 복제해 사용할 수 있습니다.
    // - Rust에서는 Clone 구현을 통해 이 패턴을 자연스럽게 표현할 수 있습니다.

    // 원본 역할을 하는 프로토타입 객체입니다.
    let prototype_cell = Cell::new("ATCGGCTA", 15);

    // 원본과 동일한 값을 가진 복제본을 만듭니다.
    let cloned_cell_1 = prototype_cell.clone_prototype();

    // 원본의 dna는 유지하고 size만 변경한 복제본을 만듭니다.
    let cloned_cell_2 = prototype_cell.with_size(20);

    // Debug 포맷({:?})으로 원본과 복제본의 상태를 확인합니다.
    println!("원본: {:?}", prototype_cell);
    println!("복제본 1: {:?}", cloned_cell_1);
    println!("복제본 2 (수정됨): {:?}", cloned_cell_2);
}
