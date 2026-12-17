// Горячие клавиши: разбор сочетаний из config.ini и регистрация в Windows.
use super::App;
use crate::util::log;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN};

/// Номера горячих клавиш для Windows — в порядке `Hotkey::ALL`.
const HOTKEY_IDS: [i32; 4] = [1, 2, 3, 4];

/// Горячие клавиши программы. Порядок — тот же, что в App::hotkeys_ok и в окне настроек.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Hotkey {
    /// Следующие обои.
    Next,
    /// В избранное / убрать из избранного.
    Fav,
    /// Открыть окно настроек.
    Open,
    /// Не нравится (больше не показывать).
    Ban,
}

impl Hotkey {
    pub(crate) const ALL: [Hotkey; 4] = [Hotkey::Next, Hotkey::Fav, Hotkey::Open, Hotkey::Ban];

    /// Место клавиши в App::hotkeys_ok.
    pub(crate) const fn index(self) -> usize {
        self as usize
    }

    /// Номер, под которым клавиша зарегистрирована в Windows (приходит в WM_HOTKEY).
    pub(crate) const fn id(self) -> i32 {
        HOTKEY_IDS[self as usize]
    }

    /// Клавиша по номеру из WM_HOTKEY (None — номер не наш).
    pub(crate) fn from_id(id: i32) -> Option<Hotkey> {
        Hotkey::ALL.into_iter().find(|k| k.id() == id)
    }
}

/// «Win+Alt+N» → (модификаторы, код клавиши). Клавиша: буква, цифра, F1–F24, стрелка, Space.
fn parse_hotkey(s: &str) -> Option<(u32, u32)> {
    let (mut mods, mut vk) = (0u32, None);
    for part in s.split('+').map(|p| p.trim().to_ascii_lowercase()) {
        match part.as_str() {
            "win" => mods |= MOD_WIN,
            "ctrl" | "control" => mods |= MOD_CONTROL,
            "alt" => mods |= MOD_ALT,
            "shift" => mods |= MOD_SHIFT,
            "left" => vk = Some(0x25),
            "up" => vk = Some(0x26),
            "right" => vk = Some(0x27),
            "down" => vk = Some(0x28),
            "space" => vk = Some(0x20),
            k if k.len() == 1 && k.chars().all(|c| c.is_ascii_alphanumeric()) => vk = Some(k.to_ascii_uppercase().as_bytes()[0] as u32),
            k if k.starts_with('f') => match k[1..].parse::<u32>() {
                Ok(n @ 1..=24) => vk = Some(0x70 + n - 1),
                _ => return None,
            },
            _ => return None,
        }
    }
    // без модификатора сочетание перехватило бы обычную клавишу во всех программах — не разрешаем
    if mods == 0 {
        return None;
    }
    vk.map(|v| (mods, v))
}

impl App {
    /// Какие горячие клавиши удалось зарегистрировать (в порядке Hotkey::ALL).
    pub(crate) fn hotkeys_ok(&self) -> [bool; 4] {
        self.hotkeys_ok
    }

    /// Горячие клавиши (работают в любом окне): следующие обои, «в избранное», окно настроек.
    /// Сочетание может быть занято другой программой — тогда оно просто не работает, а в окне
    /// настроек об этом написано.
    pub(crate) fn register_hotkeys(&mut self) {
        for key in Hotkey::ALL {
            let k = match key {
                Hotkey::Next => self.cfg.hotkey_next.clone(),
                Hotkey::Fav => self.cfg.hotkey_fav.clone(),
                Hotkey::Open => self.cfg.hotkey_open.clone(),
                Hotkey::Ban => self.cfg.hotkey_ban.clone(),
            };
            let (i, id) = (key.index(), key.id());
            // SAFETY: UnregisterHotKey только ищет сочетание по окну и номеру; если его нет — вернёт ошибку.
            unsafe { UnregisterHotKey(self.hwnd, id) };
            self.hotkeys_ok[i] = false;
            if !self.cfg.hotkeys {
                continue;
            }
            match parse_hotkey(&k) {
                Some((mods, vk)) => {
                    // SAFETY: RegisterHotKey принимает только числа и описатель нашего окна; занятое сочетание
                    // даёт ошибку (0), которую мы и проверяем.
                    self.hotkeys_ok[i] = unsafe { RegisterHotKey(self.hwnd, id, mods | MOD_NOREPEAT, vk) } != 0;
                    if !self.hotkeys_ok[i] {
                        log(&format!("горячая клавиша {k} занята другой программой"));
                    }
                }
                None => log(&format!("горячая клавиша «{k}» не распознана (пример: Win+Alt+N)")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{parse_hotkey, Hotkey, HOTKEY_IDS};

    // у каждой клавиши свой номер и своё место; номер из сообщения Windows превращается обратно в клавишу
    #[test]
    fn hotkey_ids_and_places() {
        for (i, key) in Hotkey::ALL.into_iter().enumerate() {
            assert_eq!(key.index(), i);
            assert_eq!(key.id(), HOTKEY_IDS[i]);
            assert_eq!(Hotkey::from_id(key.id()), Some(key));
        }
        // порядок — как в окне настроек: следующие обои, в избранное, открыть окно, не нравится
        assert_eq!(Hotkey::ALL, [Hotkey::Next, Hotkey::Fav, Hotkey::Open, Hotkey::Ban]);
        let mut ids = HOTKEY_IDS.to_vec();
        ids.dedup();
        assert_eq!(ids.len(), HOTKEY_IDS.len(), "номера горячих клавиш повторяются");
        // чужой номер — не наша клавиша
        for id in [0, -1, 5, 100] {
            assert_eq!(Hotkey::from_id(id), None);
        }
    }
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_WIN};

    // разбор сочетаний горячих клавиш из config.ini
    #[test]
    fn hotkeys() {
        assert_eq!(parse_hotkey("Win+Alt+N"), Some((MOD_WIN | MOD_ALT, b'N' as u32)));
        assert_eq!(parse_hotkey(" ctrl + shift + f5 "), Some((MOD_CONTROL | MOD_SHIFT, 0x74)));
        assert_eq!(parse_hotkey("Win+Right"), Some((MOD_WIN, 0x27)));
        assert_eq!(parse_hotkey("Alt+7"), Some((MOD_ALT, b'7' as u32)));
        assert_eq!(parse_hotkey("N"), None); // без модификатора — нельзя
        assert_eq!(parse_hotkey("Win+Alt"), None); // нет клавиши
        assert_eq!(parse_hotkey("Win+Ж"), None);
        assert_eq!(parse_hotkey("Win+F25"), None);
    }

    // края: клавиша «F» — это буква, а не «F без номера»; последняя названная клавиша побеждает
    #[test]
    fn hotkey_edges() {
        assert_eq!(parse_hotkey("Ctrl+F"), Some((MOD_CONTROL, b'F' as u32)));
        assert_eq!(parse_hotkey("Ctrl+F1"), Some((MOD_CONTROL, 0x70)));
        assert_eq!(parse_hotkey("Ctrl+F24"), Some((MOD_CONTROL, 0x87)));
        assert_eq!(parse_hotkey("Ctrl+F0"), None);
        assert_eq!(parse_hotkey("Control+Space"), Some((MOD_CONTROL, 0x20)));
        assert_eq!(parse_hotkey("Alt+A+B"), Some((MOD_ALT, b'B' as u32)));
        assert_eq!(parse_hotkey(""), None);
        assert_eq!(parse_hotkey("Win++N"), None); // пустая часть между плюсами
        assert_eq!(parse_hotkey("Ctrl+Enter"), None); // такую клавишу не знаем
    }
}
