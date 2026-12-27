pub struct Text {
    pub buttons: [&'static str; 5],
    pub tips: [&'static str; 5],
    pub hello: &'static str,
    pub pat: [&'static str; 6],
    pub feed: [&'static str; 4],
    pub drop: [&'static str; 3],
    pub idle: [&'static str; 4],
    pub dress: [&'static str; 2],
    pub dance: &'static str,
    pub purr: &'static str,
    pub more: &'static str,
    pub tracker_exit: &'static str,
    pub dress_failed: &'static str,
    pub dress_missing: &'static str,
}

include!("pet_text.rs");

pub fn select(lang: Option<&str>) -> &'static Text {
    match lang {
        Some("ja") => &JA,
        Some("en") => &EN,
        _ => &ZH,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_selects_toolbar_and_dialogue() {
        for lang in [None, Some(""), Some("unknown"), Some("zh")] {
            let text = select(lang);
            assert_eq!((text.buttons[1], text.hello), ("喂", "你好呀！"));
        }
        let ja = select(Some("ja"));
        assert_eq!((ja.tips[2], ja.dance), ("踊る", "一緒に踊ろう！"));
        let en = select(Some("en"));
        assert_eq!((en.tips[2], en.dance), ("Dance", "Let's dance together!"));
    }
}
