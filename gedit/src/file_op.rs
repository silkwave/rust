use std::path::PathBuf;

// 에디터에서 열려 있는 파일 정보를 담는 구조체
pub struct OpenFile {
    pub name: String,
    pub path: Option<PathBuf>,
    pub content: String,
    pub is_dirty: bool, // 수정 여부
}

impl OpenFile {
    pub fn new(name: String, path: Option<PathBuf>, content: String) -> Self {
        Self {
            name,
            path,
            content,
            is_dirty: false,
        }
    }

    pub fn new_untitled(index: usize) -> Self {
        Self {
            name: format!("Untitled {}", index),
            path: None,
            content: String::new(),
            is_dirty: false,
        }
    }
}
