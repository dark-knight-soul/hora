// Клавиатура в окне настроек: переводит клавиши Windows в действия (их выбирает focus.rs) и выполняет их.
// Нажатие элемента идёт тем же путём, что щелчок мыши (input::click), — второй копии логики нет.
//
// Клавиши приходят из двух мест: в само окно (WM_KEYDOWN) и в поле ввода города — это настоящее
// поле Windows со своей оконной процедурой; пока курсор в нём, клавиши получает оно и отдаёт сюда
// те, что ему самому не нужны (Tab, Esc, PgUp/PgDn, стрелку вниз к найденным городам).
//
// Правило для всего файла: состояние окна (UI) не держим во время вызовов Windows, которые сами
// шлют сообщения (SetFocus, закрытие окна, нажатие элемента), — иначе сообщение придёт в нашу же
// оконную процедуру, пока состояние занято.
use super::anim::{kick, set_hover};
use super::focus::{self, Act, Key};
use super::input::{click, set_slider};
use super::{CITY_EDIT, NAV, UI};
use crate::app::with_app;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::InvalidateRect;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Клавиша Windows (виртуальный код и нажатые Shift/Ctrl) → клавиша окна настроек.
/// None — клавиша не наша: с Ctrl берём только листание разделов, чтобы не перехватывать чужие сочетания.
fn key_of(vk: u16, shift: bool, ctrl: bool) -> Option<Key> {
    Some(match vk {
        VK_TAB if ctrl && shift => Key::PrevPage,
        VK_TAB if ctrl => Key::NextPage,
        VK_NEXT if ctrl => Key::NextPage,
        VK_PRIOR if ctrl => Key::PrevPage,
        _ if ctrl => return None,
        VK_TAB if shift => Key::BackTab,
        VK_TAB => Key::Tab,
        VK_LEFT => Key::Left,
        VK_RIGHT => Key::Right,
        VK_UP => Key::Up,
        VK_DOWN => Key::Down,
        VK_HOME => Key::Home,
        VK_END => Key::End,
        VK_PRIOR => Key::PageUp,
        VK_NEXT => Key::PageDown,
        VK_RETURN | VK_SPACE => Key::Press,
        VK_ESCAPE => Key::Escape,
        _ => return None,
    })
}

/// Клавиши, которые поле ввода города отдаёт окну. Остальное (стрелки влево-вправо, Home, End,
/// пробел) нужно ему самому для текста; Enter в поле ищет город — это разбирает city.rs.
fn from_edit(key: Key) -> bool {
    use Key::*;
    matches!(key, Tab | BackTab | NextPage | PrevPage | Escape | Down | PageUp | PageDown)
}

/// WM_KEYDOWN окна настроек. true — клавиша обработана.
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока (так зовёт оконная процедура).
pub(super) unsafe fn on_key_down(hwnd: HWND, wp: WPARAM, lp: LPARAM) -> bool {
    key_down(hwnd, wp, lp, false)
}

/// WM_KEYDOWN поля ввода города. true — клавишу забрало окно, полю её отдавать не нужно.
// SAFETY: parent — живое окно настроек, вызов идёт из его потока (так зовёт оконная процедура поля).
pub(super) unsafe fn on_edit_key(parent: HWND, wp: WPARAM, lp: LPARAM) -> bool {
    key_down(parent, wp, lp, true)
}

// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока.
unsafe fn key_down(hwnd: HWND, wp: WPARAM, lp: LPARAM, in_edit: bool) -> bool {
    let (shift, ctrl) = (GetKeyState(VK_SHIFT as i32) < 0, GetKeyState(VK_CONTROL as i32) < 0);
    let Some(key) = key_of(wp as u16, shift, ctrl) else {
        return false;
    };
    if in_edit && !from_edit(key) {
        return false;
    }
    let repeat = lp & (1 << 30) != 0; // клавишу держат — это автоповтор
    let transp = with_app(|a| 100 - a.cfg.backdrop_opacity.clamp(10, 100)).unwrap_or(0);
    let Some(act) = UI.with(|u| {
        let u = u.try_borrow().ok()?;
        let st = u.as_ref()?;
        // курсор в поле города — значит, фокус на нём, что бы ни помнило окно
        let focus = if in_edit { CITY_EDIT } else { st.focus };
        Some(focus::on_key(&st.stops, focus, key, st.page, transp))
    }) else {
        return false;
    };
    // стрелка вниз в поле, когда городов ещё нет, — пусть поле разбирает её само
    if in_edit && key == Key::Down && act == Act::Nothing {
        return false;
    }
    // клавиша перехода — человек пользуется клавиатурой: с этого момента рамка фокуса видна
    let nav = !matches!(key, Key::Escape | Key::PageUp | Key::PageDown);
    match act {
        Act::Nothing => {
            if nav {
                show_ring(hwnd);
            }
        }
        Act::Focus(id) => move_focus(hwnd, id),
        // нажатие, смена раздела и закрытие от автоповтора не повторяются: зажатый Enter не должен
        // щёлкать переключателем туда-сюда
        Act::Press(_) | Act::Close if repeat => {}
        Act::Press(id) if id == CITY_EDIT => move_focus(hwnd, id), // «нажать» поле — встать в него
        Act::Press(id) => {
            show_ring(hwnd);
            click(hwnd, id); // окно после этого может уже не существовать («Выйти из Hora»)
        }
        Act::Slider(v) => {
            show_ring(hwnd);
            set_slider(hwnd, v, false);
            // на диск — когда клавишу отпустят: при автоповторе это десятки значений в секунду
            with_state(|st| st.slider_unsaved = true);
        }
        Act::Scroll(how) => {
            if nav {
                show_ring(hwnd); // стрелка — тоже клавиатура: фокус, поставленный мышью, становится виден
            }
            scroll(hwnd, how);
        }
        Act::Page(page) => {
            click(hwnd, NAV + page);
            move_focus(hwnd, NAV + page);
        }
        Act::Close => {
            // не DestroyWindow: мы можем быть внутри оконной процедуры поля ввода, а оно — часть окна
            PostMessageW(hwnd, WM_CLOSE, 0, 0);
        }
    }
    true
}

/// Меняет состояние окна, если оно сейчас свободно (None — окно закрыто или состояние занято).
fn with_state<R>(f: impl FnOnce(&mut super::State) -> R) -> Option<R> {
    UI.with(|u| u.try_borrow_mut().ok()?.as_mut().map(f))
}

/// Включает рамку фокуса (человек взялся за клавиатуру).
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока.
unsafe fn show_ring(hwnd: HWND) {
    let changed = with_state(|st| !std::mem::replace(&mut st.focus_ring, true)).unwrap_or(false);
    if changed {
        InvalidateRect(hwnd, std::ptr::null(), 0);
    }
}

/// Мышью что-то нажали: рамка фокуса гаснет — как принято в Windows.
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока.
pub(super) unsafe fn hide_ring(hwnd: HWND) {
    let changed = with_state(|st| std::mem::replace(&mut st.focus_ring, false)).unwrap_or(false);
    if changed {
        InvalidateRect(hwnd, std::ptr::null(), 0);
    }
}

/// Элемент нажали мышью: фокус теперь на нём (без рамки), и Tab пойдёт дальше отсюда.
/// Пока курсор стоит в поле города, фокус остаётся в поле: нажав «Найти» мышью, человек
/// продолжает печатать — так было и до клавиатуры.
// SAFETY: вызов из потока окна настроек; GetFocus только спрашивает, у какого окна клавиатура.
pub(super) unsafe fn focus_by_mouse(id: usize) {
    if id == 0 {
        return;
    }
    let edit = UI.with(|u| u.try_borrow().ok().and_then(|u| u.as_ref().map(|st| st.edit)));
    if edit.is_some_and(|e| !e.is_null() && GetFocus() == e) {
        return;
    }
    save_slider();
    with_state(|st| st.focus = id);
}

/// Переводит фокус на элемент id: рамка включается, содержимое после кадра подкрутится к нему.
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока.
unsafe fn move_focus(hwnd: HWND, id: usize) {
    save_slider(); // уходим с ползунка — его значение пора сохранить
    with_state(|st| {
        st.focus = id;
        st.focus_ring = true;
        st.reveal = true;
    });
    InvalidateRect(hwnd, std::ptr::null(), 0);
    sync_edit_focus(hwnd);
}

/// Курсор Windows — туда же, где фокус окна: фокус на поле города — курсор в поле, фокус ушёл
/// с поля — курсор возвращается окну (иначе клавиши так и шли бы в поле).
/// Зовётся после каждого кадра: поле, до которого дошли по Tab, могло быть за краем окна и
/// появиться только после прокрутки.
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока. Состояние окна здесь не держим:
// SetFocus сразу шлёт сообщения и окну, и полю.
pub(super) unsafe fn sync_edit_focus(hwnd: HWND) {
    let Some((focus, edit)) = UI.with(|u| u.try_borrow().ok().and_then(|u| u.as_ref().map(|st| (st.focus, st.edit)))) else {
        return;
    };
    if edit.is_null() {
        return;
    }
    let now = GetFocus();
    if focus == CITY_EDIT {
        // только если клавиатура сейчас у нашего окна: у чужих программ фокус не отбираем
        if now == hwnd && IsWindowVisible(edit) != 0 {
            SetFocus(edit);
        }
    } else if now == edit {
        SetFocus(hwnd);
    }
}

/// Курсор встал в поле города (Tab или щелчок мыши по полю): фокус окна — на поле.
// SAFETY: parent — живое окно настроек, вызов идёт из его потока (так зовёт оконная процедура поля).
pub(super) unsafe fn on_edit_focused(parent: HWND) {
    let ring = with_state(|st| {
        let moved = st.focus != CITY_EDIT;
        st.focus = CITY_EDIT;
        moved && st.focus_ring
    });
    if ring == Some(true) {
        InvalidateRect(parent, std::ptr::null(), 0); // рамка переехала на поле
    }
}

/// Сохраняет значение ползунка, сдвинутого стрелками (клавишу отпустили или фокус ушёл), и
/// перерисовывает часы на рабочем столе — то же, что делает мышь, отпуская ручку.
pub(super) fn save_slider() {
    if with_state(|st| std::mem::replace(&mut st.slider_unsaved, false)) == Some(true) {
        with_app(|a| {
            a.save_cfg();
            a.tick_clock();
        });
    }
}

/// Прокрутка с клавиатуры: как колесо мыши — меняется цель, содержимое плавно к ней едет.
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока.
unsafe fn scroll(hwnd: HWND, how: focus::Scroll) {
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    GetClientRect(hwnd, &mut rc);
    UI.with(|u| {
        let Ok(mut u) = u.try_borrow_mut() else { return };
        let Some(st) = u.as_mut() else { return };
        let view = rc.bottom as f32;
        let max = (st.content_h - view).max(0.0);
        let target = focus::scrolled(st.scroll_target, how, view, max, st.s);
        if target != st.scroll_target {
            st.scroll_target = target;
            // содержимое уезжает из-под курсора мыши — подсветку гасим, как при колесе
            set_hover(hwnd, st, 0);
            kick(hwnd, st);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_keys_become_window_actions() {
        let plain = |vk| key_of(vk, false, false);
        assert_eq!(plain(VK_TAB), Some(Key::Tab));
        assert_eq!(key_of(VK_TAB, true, false), Some(Key::BackTab));
        assert_eq!(plain(VK_LEFT), Some(Key::Left));
        assert_eq!(plain(VK_RIGHT), Some(Key::Right));
        assert_eq!(plain(VK_UP), Some(Key::Up));
        assert_eq!(plain(VK_DOWN), Some(Key::Down));
        assert_eq!(plain(VK_HOME), Some(Key::Home));
        assert_eq!(plain(VK_END), Some(Key::End));
        assert_eq!(plain(VK_PRIOR), Some(Key::PageUp));
        assert_eq!(plain(VK_NEXT), Some(Key::PageDown));
        assert_eq!(plain(VK_RETURN), Some(Key::Press));
        assert_eq!(plain(VK_SPACE), Some(Key::Press));
        assert_eq!(plain(VK_ESCAPE), Some(Key::Escape));
        // Shift стрелкам и Enter не мешает
        assert_eq!(key_of(VK_DOWN, true, false), Some(Key::Down));
        assert_eq!(key_of(VK_RETURN, true, false), Some(Key::Press));
        // буквы, цифры и F-клавиши — не наши
        for vk in [VK_A, VK_1, VK_F1, VK_F5, VK_DELETE, VK_BACK] {
            assert_eq!(plain(vk), None, "клавиша {vk:#x}");
        }
    }

    #[test]
    fn ctrl_only_switches_sections() {
        assert_eq!(key_of(VK_TAB, false, true), Some(Key::NextPage));
        assert_eq!(key_of(VK_TAB, true, true), Some(Key::PrevPage));
        assert_eq!(key_of(VK_NEXT, false, true), Some(Key::NextPage));
        assert_eq!(key_of(VK_PRIOR, false, true), Some(Key::PrevPage));
        // остальное с Ctrl не трогаем: Ctrl+Enter или Ctrl+пробел ничего не должны нажимать
        for vk in [
            VK_RETURN, VK_SPACE, VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN, VK_HOME, VK_END, VK_ESCAPE, VK_A,
        ] {
            assert_eq!(key_of(vk, false, true), None, "Ctrl + {vk:#x}");
        }
    }

    #[test]
    fn city_field_keeps_the_keys_it_needs_for_text() {
        // полю остаются: движение курсора по тексту и пробел; Enter в нём ищет город (city.rs)
        for key in [Key::Left, Key::Right, Key::Home, Key::End, Key::Up, Key::Press] {
            assert!(!from_edit(key), "{key:?} нужна самому полю");
        }
        // окну уходят: выход из поля, листание разделов, прокрутка, закрытие и стрелка вниз к городам
        let to_window = [
            Key::Tab,
            Key::BackTab,
            Key::NextPage,
            Key::PrevPage,
            Key::Escape,
            Key::Down,
            Key::PageUp,
            Key::PageDown,
        ];
        for key in to_window {
            assert!(from_edit(key), "{key:?} поле отдаёт окну");
        }
    }

    #[test]
    fn closed_window_ignores_keyboard_helpers() {
        // в потоке теста окна нет: запросы к состоянию ничего не делают и не падают
        assert_eq!(with_state(|st| st.focus), None);
        save_slider();
    }
}
