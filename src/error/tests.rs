use super::Code;
use serde_json::json;

#[test]
fn every_error_has_documented_status_and_recovery_instructions() {
    let guide = include_str!("../../ERRORS.md");
    for code in Code::ALL {
        let details = code.details();
        let name = json!(code);
        let action = details.action.replace('<', "&lt;").replace('>', "&gt;");
        let row = format!(
            "| `{}` | {} | {} | {} | {} |",
            name.as_str().unwrap(),
            details.status.as_u16(),
            if details.retryable { "是" } else { "否" },
            details.message,
            action,
        );
        assert!(
            guide.lines().any(|line| line == row),
            "请同步更新 ERRORS.md 中的 {name}"
        );
    }
}
