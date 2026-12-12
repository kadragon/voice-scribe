use std::cell::Cell;

thread_local! {
    static KOREAN: Cell<bool> = const { Cell::new(true) };
}

pub fn set_language(language: &str) {
    KOREAN.set(language == "ko");
}

pub fn tr<'a>(english: &'a str, korean: &'a str) -> &'a str {
    if KOREAN.get() { korean } else { english }
}

pub fn message(text: &str) -> &str {
    if !KOREAN.get() {
        return text;
    }
    match text {
        "Audio unavailable or unsupported" => "오디오를 열 수 없거나 지원하지 않는 형식입니다.",
        "No recoverable audio" => "복구할 수 있는 오디오가 없습니다.",
        "Recording path changed" => "녹음 경로가 변경되었습니다.",
        "Source removed or replaced" => "원본 파일이 삭제되거나 교체되었습니다.",
        "Install the selected model and retry" => "선택한 모델을 설치한 후 다시 시도하세요.",
        "No speech detected. Check the source." => "음성을 찾지 못했습니다. 원본을 확인하세요.",
        "Checksum mismatch" => "파일 검증에 실패했습니다.",
        "Missing timestamps" => "시간 정보가 없습니다.",
        "Local inference failed" => "이 Mac에서 전사하지 못했습니다.",
        "Consent and a name are required" => "화자의 동의와 이름이 필요합니다.",
        "Insufficient separation" => "화자 간 음성을 구분하기 어렵습니다.",
        "Speaker model checksum failed" => "화자 모델 파일 검증에 실패했습니다.",
        "Need a longer speech sample" => "더 긴 음성 샘플이 필요합니다.",
        "Not a regular audio file" => "일반 오디오 파일을 선택하세요.",
        "Recording was replaced" => "녹음 파일이 교체되었습니다.",
        "Not a regular note" => "일반 노트 파일을 선택하세요.",
        "Invalid audio path" => "오디오 경로가 잘못되었습니다.",
        "Unmatched delimiter" => "구분 기호의 짝이 맞지 않습니다.",
        "Unclosed slot" => "닫히지 않은 항목이 있습니다.",
        "Unknown template slot" => "알 수 없는 서식 항목입니다.",
        "Keep the transcript slot. Front matter is generated automatically." => {
            "전사문 항목을 유지하세요. 문서 앞부분의 메타데이터는 자동으로 생성됩니다."
        }
        _ => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use voice_scribe::library::Settings;

    #[test]
    fn menu_preference_survives_upgrade_and_restart() {
        let mut json = serde_json::to_value(Settings::new(".".as_ref())).unwrap();
        json.as_object_mut().unwrap().remove("ui_language");
        let mut s: Settings = serde_json::from_value(json).unwrap();
        assert_eq!(s.ui_language, "ko");
        for code in ["en", "ko"] {
            s.ui_language = code.into();
            s = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
            set_language(&s.ui_language);
            assert_eq!(tr("en", "ko"), code);
            assert_eq!(s.language, "ko");
        }
    }
}
