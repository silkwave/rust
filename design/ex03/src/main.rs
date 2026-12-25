// 제품군 A와 B의 인터페이스입니다.
//
// 추상 팩토리 패턴에서는 서로 관련 있는 여러 제품을 하나의 제품군으로 묶습니다.
// 여기서는 Chair와 Sofa가 같은 스타일의 가구 세트를 구성합니다.
pub trait Chair { fn sit_on(&self); }
pub trait Sofa { fn lounge_on(&self); }

// 구체적인 제품군: 모던 스타일
//
// ModernChair와 ModernSofa는 같은 "모던" 스타일 제품군에 속합니다.
// 클라이언트가 ModernFurnitureFactory를 사용하면 모던 스타일의 의자와 소파를 함께 받게 됩니다.
pub struct ModernChair;
impl Chair for ModernChair { fn sit_on(&self) { println!("모던 의자에 앉습니다."); } }
pub struct ModernSofa;
impl Sofa for ModernSofa { fn lounge_on(&self) { println!("모던 소파에 눕습니다."); } }

// 추상 팩토리 트레이트입니다.
//
// FurnitureFactory는 관련 제품들을 생성하는 메서드를 한곳에 모읍니다.
// 이 트레이트를 사용하는 코드는 구체적인 가구 스타일을 몰라도 Chair와 Sofa를 만들 수 있습니다.
pub trait FurnitureFactory {
    // Box<dyn Chair>와 Box<dyn Sofa>를 반환하므로,
    // 실제 반환 타입이 ModernChair인지 다른 스타일의 Chair인지 클라이언트는 알 필요가 없습니다.
    fn create_chair(&self) -> Box<dyn Chair>;
    fn create_sofa(&self) -> Box<dyn Sofa>;
}

// 구체적인 팩토리: 모던 가구 공장
//
// 하나의 팩토리가 같은 제품군에 속한 객체들을 일관되게 생성합니다.
// 예를 들어 VictorianFurnitureFactory를 추가한다면 VictorianChair와 VictorianSofa를 반환하게 만들 수 있습니다.
pub struct ModernFurnitureFactory;
impl FurnitureFactory for ModernFurnitureFactory {
    fn create_chair(&self) -> Box<dyn Chair> { Box::new(ModernChair) }
    fn create_sofa(&self) -> Box<dyn Sofa> { Box::new(ModernSofa) }
}

fn main() {

    // 3. 추상 팩토리 패턴 (Abstract Factory)
    //
    // 목적:
    // - 서로 관련 있는 객체들을 구체 클래스에 의존하지 않고 생성합니다.
    // - 제품군 전체를 교체하기 쉽게 만듭니다.
    // - 클라이언트 코드가 ModernChair, ModernSofa 같은 구체 타입을 직접 알 필요가 없습니다.

    // 클라이언트는 FurnitureFactory 트레이트만 바라봅니다.
    // 어떤 스타일의 가구가 생성되는지는 factory에 담긴 구체 타입이 결정합니다.
    let factory: Box<dyn FurnitureFactory> = Box::new(ModernFurnitureFactory);

    // 같은 팩토리에서 만들어진 제품이므로 스타일 일관성이 유지됩니다.
    let chair = factory.create_chair();
    let sofa = factory.create_sofa();
    
    chair.sit_on();
    sofa.lounge_on();
}
