// Строка состояния: что программа сделала последним. Её видно в меню трея и в окне настроек.
//
// Ошибка отмечается отдельным признаком, а не словами в тексте: текст зависит от языка (и язык могли
// сменить уже после ошибки), а окну надо знать точно, красить ли строку красным. Поля закрыты:
// поменять текст можно только через say и fail, поэтому признак не может остаться от прошлой записи.

/// Последняя строка состояния.
#[derive(Default)]
pub(crate) struct Status {
    text: String,
    failed: bool,
}

impl Status {
    /// Обычная запись: что сейчас происходит или что сделано. Прежняя ошибка этим снимается.
    pub(super) fn say(&mut self, text: String) {
        self.text = text;
        self.failed = false;
    }

    /// Запись об ошибке.
    pub(super) fn fail(&mut self, text: String) {
        self.text = text;
        self.failed = true;
    }

    /// Текст строки (пусто — пока сказать нечего).
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    /// Эта строка — сообщение об ошибке?
    pub(crate) fn is_error(&self) -> bool {
        self.failed
    }
}

#[cfg(test)]
mod tests {
    use super::Status;

    #[test]
    fn nothing_said_yet() {
        let s = Status::default();
        assert_eq!(s.text(), "");
        assert!(!s.is_error());
    }

    // Признак ошибки ставит только fail, а любая следующая запись его снимает: иначе имя новых обоев
    // после неудачной попытки осталось бы в окне красным.
    #[test]
    fn error_mark_lives_until_the_next_record() {
        let mut s = Status::default();
        s.fail("ошибка: нет сети".into());
        assert!(s.is_error());
        assert_eq!(s.text(), "ошибка: нет сети");
        s.say("море.jpg".into());
        assert!(!s.is_error());
        assert_eq!(s.text(), "море.jpg");
        // две ошибки подряд — по-прежнему ошибка, текст последней
        s.fail("error: no network".into());
        s.fail("error: timeout".into());
        assert!(s.is_error());
        assert_eq!(s.text(), "error: timeout");
    }

    // Раньше ошибку узнавали по началу текста («ошибка: » или «error: »). Теперь обычная запись
    // ошибкой не считается, какими бы словами она ни начиналась, — и наоборот.
    #[test]
    fn error_is_a_mark_not_a_word_in_the_text() {
        let mut s = Status::default();
        s.say("error: это название видео".into());
        assert!(!s.is_error());
        s.fail("не удалось запустить подбор обоев".into());
        assert!(s.is_error());
    }
}
