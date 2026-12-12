//! Скрипт, который оболочка внедряет в страницу Lampa до её загрузки.

const SHELL: &str = include_str!("../../page/lampa-shell.js");

/// Мост оболочки и общий скрипт. Выполняются только в верхнем документе по адресу
/// приложения: вложенные страницы и чужие сайты доступа к ядру не получают.
pub fn script(bridge: &str, origin: &str) -> String {
    let origin = serde_json::Value::from(origin);
    format!(
        "if (window.top === window && location.origin === {origin}) {{\n{bridge}\n;\n{SHELL}\n}}\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_is_guarded_by_origin() {
        let text = script("/*bridge*/", "http://tauri.localhost");
        assert!(text.starts_with(
            "if (window.top === window && location.origin === \"http://tauri.localhost\") {"
        ));
        let bridge = text.find("/*bridge*/").unwrap();
        let shell = text.find("__lampaBridge").unwrap();
        assert!(bridge < shell);
        assert!(text.trim_end().ends_with('}'));
    }
}
