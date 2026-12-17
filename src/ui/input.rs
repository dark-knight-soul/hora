// Мышь в окне настроек: что под курсором, наведение, колесо, нажатия и ползунок.
// Нажатие на элемент — это либо переход по разделам, либо та же команда, что в меню трея.
// Клавиатура (keys.rs) нажимает элементы через тот же click, что и мышь.
use super::anim::{kick, set_hover};
use super::city::{pick_city, start_search};
use super::keys::{focus_by_mouse, hide_ring};
use super::theme::apply_titlebar;
use super::{State, CITY_PICK, CITY_SEARCH, NAV, PAGES, SLIDER_PLATE, UI};
use crate::app::{autostart_enabled, with_app};
use crate::menu::{After, Command};
use crate::util::wide;
use crate::winproc;
use std::cell::Cell;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::InvalidateRect;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

thread_local! {
    static AUTOSTART_CACHE: Cell<Option<(std::time::Instant, bool)>> = const { Cell::new(None) };
}
/// Автозапуск включён? Реестр читаем не чаще раза в секунду (кадры анимации идут 60 раз в секунду).
pub(super) fn autostart_cached() -> bool {
    AUTOSTART_CACHE.with(|c| match c.get() {
        Some((t, v)) if t.elapsed().as_millis() < 1000 => v,
        _ => {
            let v = autostart_enabled();
            c.set(Some((std::time::Instant::now(), v)));
            v
        }
    })
}

/// Номер элемента под точкой (x, y) или 0. Области перебираются с конца: что нарисовано позже,
/// лежит выше. Левый и верхний край входят в область, правый и нижний — нет.
fn hit_in(hits: &[(RECT, usize)], x: i32, y: i32) -> usize {
    hits.iter()
        .rev()
        .find(|(r, _)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
        .map(|h| h.1)
        .unwrap_or(0)
}

/// Номер элемента последнего кадра под точкой (x, y) или 0.
pub(super) fn hit_at(st: &State, x: i32, y: i32) -> usize {
    hit_in(&st.hits, x, y)
}

/// Что нажать, когда кнопку мыши отпустили: pressed — на чём её нажали, under — что под курсором
/// сейчас (0 — ничего). Нажатие засчитывается, только если это один и тот же элемент — как у обычных
/// кнопок Windows: передумал — увёл мышь в сторону и отпустил, ничего не случилось.
fn released(pressed: usize, under: usize) -> usize {
    if pressed != 0 && pressed == under {
        pressed
    } else {
        0
    }
}

/// Что подсветить под курсором: пока кнопка мыши зажата на элементе, подсвечивается только он
/// (и гаснет, когда мышь с него уводят) — видно, сработает ли нажатие, если отпустить.
fn hover_for(pressed: usize, under: usize) -> usize {
    if pressed == 0 || pressed == under {
        under
    } else {
        0
    }
}

/// Номер элемента под точкой (x, y), если она внутри окна. Пока кнопка зажата, мышь «захвачена» и
/// её координаты приходят и из-за края окна — а области элементов, прокрученных за край, там есть.
// SAFETY: hwnd — живое окно настроек; rc — локальная переменная.
unsafe fn hit_inside(hwnd: HWND, st: &State, x: i32, y: i32) -> usize {
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    GetClientRect(hwnd, &mut rc);
    if x < 0 || y < 0 || x >= rc.right || y >= rc.bottom {
        return 0;
    }
    hit_at(st, x, y)
}

/// Забыть, на чём нажали кнопку мыши (захват мыши отобрали или кнопку отпустили не у нас).
pub(super) fn forget_press() {
    UI.with(|u| {
        if let Ok(mut u) = u.try_borrow_mut() {
            if let Some(st) = u.as_mut() {
                st.pressed = 0;
            }
        }
    });
}

/// Мышь движется над окном: следим за её уходом и подсвечиваем элемент под курсором.
/// lbutton — левая кнопка сейчас зажата.
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока (так зовёт оконная процедура).
pub(super) unsafe fn on_mouse_move(hwnd: HWND, lx: i32, ly: i32, lbutton: bool) -> LRESULT {
    // кнопку отпустили, а мы этого не увидели (например, над чужим окном поверх нашего) — нажатие отменяется
    let lost = UI.with(|u| {
        let mut u = u.borrow_mut();
        match u.as_mut() {
            Some(st) if st.pressed != 0 && !lbutton => {
                st.pressed = 0;
                true
            }
            _ => false,
        }
    });
    if lost {
        ReleaseCapture(); // состояние окна здесь уже не держим: Windows тут же пришлёт WM_CAPTURECHANGED
    }
    UI.with(|u| {
        if let Some(st) = u.borrow_mut().as_mut() {
            if !st.tracking {
                let mut t = windows_sys::Win32::UI::Input::KeyboardAndMouse::TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<windows_sys::Win32::UI::Input::KeyboardAndMouse::TRACKMOUSEEVENT>() as u32,
                    dwFlags: windows_sys::Win32::UI::Input::KeyboardAndMouse::TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                windows_sys::Win32::UI::Input::KeyboardAndMouse::TrackMouseEvent(&mut t);
                st.tracking = true;
            }
            let h = hover_for(st.pressed, hit_inside(hwnd, st, lx, ly));
            set_hover(hwnd, st, h);
        }
    });
    0
}

/// Мышь ушла из окна: подсветка гаснет.
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока (так зовёт оконная процедура).
pub(super) unsafe fn on_mouse_leave(hwnd: HWND) -> LRESULT {
    UI.with(|u| {
        if let Some(st) = u.borrow_mut().as_mut() {
            st.tracking = false;
            set_hover(hwnd, st, 0);
        }
    });
    0
}

/// Колесо мыши: задаёт цель прокрутки, а содержимое плавно к ней едет.
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока (так зовёт оконная процедура).
pub(super) unsafe fn on_wheel(hwnd: HWND, wp: WPARAM) -> LRESULT {
    let delta = ((wp >> 16) & 0xFFFF) as i16 as f32 / 120.0;
    UI.with(|u| {
        if let Some(st) = u.borrow_mut().as_mut() {
            let mut rc = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            GetClientRect(hwnd, &mut rc);
            let max = (st.content_h - rc.bottom as f32).max(0.0);
            // колесо задаёт цель, а прокрутка плавно к ней едет
            st.scroll_target = (st.scroll_target - delta * 110.0 * st.s).clamp(0.0, max);
            set_hover(hwnd, st, 0);
            kick(hwnd, st);
        }
    });
    0
}

/// Левая кнопка нажата: на ползунке — начинаем его тянуть; на остальном — запоминаем, на чём нажали
/// (сработает оно при отпускании, и только если мышь всё ещё на том же элементе).
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока (так зовёт оконная процедура).
pub(super) unsafe fn on_lbutton_down(hwnd: HWND, lx: i32, ly: i32) -> LRESULT {
    hide_ring(hwnd); // взялись за мышь — рамка фокуса клавиатуры гаснет
    let hit = UI.with(|u| {
        let mut u = u.borrow_mut();
        let Some(st) = u.as_mut() else { return 0 };
        let hit = hit_at(st, lx, ly);
        if hit == SLIDER_PLATE {
            st.dragging = true;
        } else {
            st.pressed = hit;
        }
        hit
    });
    if hit == SLIDER_PLATE {
        focus_by_mouse(SLIDER_PLATE);
        SetCapture(hwnd);
        slider_to(hwnd, lx, false);
    } else if hit != 0 {
        // «захват» мыши: отпускание придёт нам, даже если мышь увели за край окна, —
        // иначе нажатие осталось бы «висеть» до следующего щелчка
        SetCapture(hwnd);
    }
    0
}

/// Левая кнопка отпущена: закончить перетаскивание ползунка или нажать элемент под курсором.
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока (так зовёт оконная процедура).
pub(super) unsafe fn on_lbutton_up(hwnd: HWND, lx: i32, ly: i32) -> LRESULT {
    let was_drag = UI.with(|u| {
        let mut u = u.borrow_mut();
        match u.as_mut() {
            Some(st) if st.dragging => {
                st.dragging = false;
                true
            }
            _ => false,
        }
    });
    if was_drag {
        ReleaseCapture();
        slider_to(hwnd, lx, true);
        return 0;
    }
    // на чём нажимали и что под курсором теперь; подсветка — по тому, что под курсором
    let (pressed, under) = UI.with(|u| {
        let mut u = u.borrow_mut();
        let Some(st) = u.as_mut() else { return (0, 0) };
        let pressed = std::mem::take(&mut st.pressed);
        let under = hit_inside(hwnd, st, lx, ly);
        set_hover(hwnd, st, under);
        // после захвата Windows могла перестать следить за уходом мыши из окна — попросим заново
        st.tracking = false;
        (pressed, under)
    });
    if pressed != 0 {
        ReleaseCapture(); // состояние окна уже не держим: Windows тут же пришлёт WM_CAPTURECHANGED
    }
    let id = released(pressed, under);
    focus_by_mouse(id); // Tab после щелчка пойдёт дальше от нажатого элемента
    click(hwnd, id);
    0
}

/// Прозрачность подложки в процентах (0..90, шагом 5) по положению мыши mx на дорожке ползунка,
/// которая начинается в точке tx и имеет ширину tw.
fn slider_transp(mx: i32, tx: f32, tw: f32) -> u32 {
    let v = ((mx as f32 - tx) / tw.max(1.0)).clamp(0.0, 1.0);
    ((v * 90.0) / 5.0).round() as u32 * 5 // шаг 5%
}

/// Ползунок прозрачности подложки: значение по положению мыши. Пока тянем — меняется только
/// предпросмотр в окне; когда отпустили (commit) — сохраняем и перерисовываем часы на рабочем столе.
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока (так зовёт оконная процедура).
pub(super) unsafe fn slider_to(hwnd: HWND, mx: i32, commit: bool) {
    let Some((tx, tw)) = UI.with(|u| u.borrow().as_ref().and_then(|s| s.slider_track)) else {
        return;
    };
    set_slider(hwnd, slider_transp(mx, tx, tw), commit);
}

/// Ставит прозрачность подложки (0..90 %) — общий путь для мыши и для стрелок клавиатуры.
/// commit — сохранить настройки и перерисовать часы на рабочем столе; без него меняется только
/// предпросмотр в окне.
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока (так зовёт оконная процедура).
pub(super) unsafe fn set_slider(hwnd: HWND, transp: u32, commit: bool) {
    let changed = with_app(|a| {
        let new = 100 - transp.min(90);
        let changed = a.cfg.backdrop_opacity != new;
        a.cfg.backdrop_opacity = new;
        if commit {
            a.save_cfg();
            a.tick_clock();
        }
        changed
    })
    .unwrap_or(false);
    // значение идёт шагами по 5% — пока шаг тот же, окно не перерисовываем
    if changed || commit {
        InvalidateRect(hwnd, std::ptr::null(), 0);
    }
}

/// Закончить перетаскивание ползунка (если оно шло): сохранить значение и перерисовать часы.
pub(super) fn end_drag() {
    let was = UI.with(|u| {
        u.borrow_mut()
            .as_mut()
            .map(|s| std::mem::replace(&mut s.dragging, false))
            .unwrap_or(false)
    });
    if was {
        with_app(|a| {
            a.save_cfg();
            a.tick_clock();
        });
    }
}

/// Нажатие на элемент: переход по разделам или та же команда, что в меню трея.
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока (так зовёт оконная процедура).
pub(super) unsafe fn click(hwnd: HWND, id: usize) {
    if id == 0 {
        return;
    }
    if id == CITY_SEARCH {
        start_search(hwnd);
        return;
    }
    if (CITY_PICK..CITY_PICK + 10).contains(&id) {
        click_city(hwnd, id);
        return;
    }
    if (NAV..NAV + PAGES.len()).contains(&id) {
        click_nav(hwnd, id);
        return;
    }
    // всё остальное — команды программы; здесь единственное место, где номер области нажатия
    // снова становится командой
    if let Some(cmd) = Command::from_id(id) {
        click_command(hwnd, cmd);
    }
}

/// Выбран город из найденных: очистить поиск и запомнить город.
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока (так зовёт оконная процедура).
unsafe fn click_city(hwnd: HWND, id: usize) {
    let city = UI.with(|u| u.borrow().as_ref().and_then(|s| s.results.get(id - CITY_PICK).cloned()));
    if let Some(c) = city {
        let edit = UI.with(|u| {
            u.borrow_mut().as_mut().map(|st| {
                st.results.clear();
                st.search_status.clear();
                st.search_failed = false;
                st.edit
            })
        });
        if let Some(edit) = edit.filter(|e| !e.is_null()) {
            SetWindowTextW(edit, wide("").as_ptr());
        }
        pick_city(&c);
    }
    InvalidateRect(hwnd, std::ptr::null(), 0);
}

/// Переход на другой раздел: прокрутка в начало, раздел плавно «въезжает».
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока (так зовёт оконная процедура).
unsafe fn click_nav(hwnd: HWND, id: usize) {
    UI.with(|u| {
        if let Some(st) = u.borrow_mut().as_mut() {
            st.page = id - NAV;
            st.scroll = 0.0;
            st.scroll_target = 0.0;
            st.page_t = 0.0;
            kick(hwnd, st);
        }
    });
    InvalidateRect(hwnd, std::ptr::null(), 0);
}

/// Для переключателей (вкл/выкл) — их состояние до нажатия; для остальных команд — None.
fn switch_state(cmd: Command) -> Option<bool> {
    with_app(|a| match cmd {
        Command::Pause => Some(a.cfg.paused),
        Command::ClockOn => Some(a.cfg.clock),
        Command::Seconds => Some(a.cfg.seconds),
        Command::H24 => Some(a.cfg.is_24h()),
        Command::Shadow => Some(a.cfg.shadow),
        Command::Glow => Some(a.cfg.pixel_glow),
        Command::Blink => Some(a.cfg.blink_colon),
        Command::Hotkeys => Some(a.cfg.hotkeys),
        Command::WeatherOn => Some(a.cfg.weather),
        Command::SchedOn => Some(a.cfg.schedule),
        Command::UpdateAuto => Some(a.cfg.update_check),
        Command::LiveBattery => Some(a.cfg.live_battery),
        Command::VideoRotate => Some(a.cfg.video_rotate),
        Command::Autostart => Some(autostart_enabled()),
        // остальные команды — не переключатели: кнопки и выбор из списка
        _ => None,
    })
    .flatten()
}

/// Команда выполнена — показать её результат в окне.
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока.
pub(super) unsafe fn after_command(hwnd: HWND, cmd: Command) {
    AUTOSTART_CACHE.with(|c| c.set(None)); // автозапуск мог переключиться — перечитать
    if matches!(cmd, Command::UiTheme(_)) {
        apply_titlebar(hwnd);
    }
    InvalidateRect(hwnd, std::ptr::null(), 0);
}

/// Команда меню: выполнить её тем же кодом, что и меню в трее, и показать результат.
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока (так зовёт оконная процедура).
unsafe fn click_command(hwnd: HWND, cmd: Command) {
    // переключатели (вкл/выкл): запоминаем прежнее состояние, чтобы ручка плавно переехала
    let switch_was = switch_state(cmd);
    if let Some(was) = switch_was {
        UI.with(|u| {
            if let Some(st) = u.borrow_mut().as_mut() {
                st.switch_anim = Some((cmd.id(), 0.0, !was));
                kick(hwnd, st);
            }
        });
    }
    // None — состояние программы занято. Раньше нажатие на этом пропадало; теперь команда запомнена:
    // главное окно выполнит её через мгновение и само обновит это окно (ui::command_done).
    let Some(after) = winproc::run_command(cmd) else { return };
    match after {
        After::Nothing | After::Settings => {}
        // не открылось — winproc скажет об этом уведомлением: иначе кнопка будто «не нажалась»
        After::Open(p) => winproc::open_or_tell(hwnd, p.as_os_str()),
        After::Quit => {
            winproc::quit();
            return;
        }
    }
    after_command(hwnd, cmd);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT { left, top, right, bottom }
    }

    #[test]
    fn hit_test_includes_left_top_and_excludes_right_bottom() {
        let hits = [(area(10, 20, 30, 40), 7)];
        assert_eq!(hit_in(&hits, 10, 20), 7, "левый верхний угол входит");
        assert_eq!(hit_in(&hits, 29, 39), 7, "последняя точка внутри");
        assert_eq!(hit_in(&hits, 30, 30), 0, "правый край не входит");
        assert_eq!(hit_in(&hits, 20, 40), 0, "нижний край не входит");
        assert_eq!(hit_in(&hits, 9, 30), 0);
        assert_eq!(hit_in(&hits, 20, 19), 0);
        assert_eq!(hit_in(&[], 20, 30), 0, "нет областей — нет попадания");
    }

    #[test]
    fn later_drawn_area_wins_where_areas_overlap() {
        // карточка, а на ней кнопка: нажатие по кнопке — это кнопка, рядом — карточка
        let hits = [(area(0, 0, 100, 100), 1), (area(40, 40, 60, 60), 2)];
        assert_eq!(hit_in(&hits, 50, 50), 2);
        assert_eq!(hit_in(&hits, 10, 10), 1);
        assert_eq!(hit_in(&hits, 60, 60), 1, "сразу за краем кнопки — снова карточка");
        assert_eq!(hit_in(&hits, 150, 50), 0);
        // пустая и «вывернутая» область не ловят ничего
        let odd = [(area(10, 10, 10, 50), 3), (area(30, 30, 20, 20), 4)];
        assert_eq!(hit_in(&odd, 10, 20), 0);
        assert_eq!(hit_in(&odd, 25, 25), 0);
    }

    #[test]
    fn click_needs_press_and_release_on_the_same_element() {
        assert_eq!(released(7, 7), 7, "нажали и отпустили на одном элементе — нажатие");
        assert_eq!(released(7, 9), 0, "увели на соседний — ничего");
        assert_eq!(released(7, 0), 0, "увели на пустое место или за край окна — ничего");
        assert_eq!(released(0, 9), 0, "нажали на пустом месте, отпустили над кнопкой — ничего");
        assert_eq!(released(0, 0), 0);
    }

    #[test]
    fn pressed_element_is_the_only_one_highlighted() {
        // кнопка не зажата — подсвечивается то, что под курсором
        assert_eq!(hover_for(0, 5), 5);
        assert_eq!(hover_for(0, 0), 0);
        // зажата на элементе 5: он горит, пока мышь на нём, и гаснет, когда её уводят
        assert_eq!(hover_for(5, 5), 5);
        assert_eq!(hover_for(5, 6), 0, "соседний элемент не загорается: нажатие по нему не сработает");
        assert_eq!(hover_for(5, 0), 0);
    }

    #[test]
    fn slider_position_becomes_percent_in_steps_of_five() {
        // дорожка от 100 до 280 (ширина 180): 2 точки на процент
        assert_eq!(slider_transp(100, 100.0, 180.0), 0);
        assert_eq!(slider_transp(280, 100.0, 180.0), 90);
        assert_eq!(slider_transp(190, 100.0, 180.0), 45);
        assert_eq!(slider_transp(110, 100.0, 180.0), 5);
        assert_eq!(slider_transp(104, 100.0, 180.0), 0, "ближе к нулю, чем к пяти");
        assert_eq!(slider_transp(106, 100.0, 180.0), 5);
        // мышь ушла за края дорожки — крайние значения
        assert_eq!(slider_transp(-500, 100.0, 180.0), 0);
        assert_eq!(slider_transp(5000, 100.0, 180.0), 90);
        // каждое значение кратно пяти и не больше 90
        for mx in 90..300 {
            let v = slider_transp(mx, 100.0, 180.0);
            assert_eq!(v % 5, 0, "мышь {mx}: {v}");
            assert!(v <= 90, "мышь {mx}: {v}");
        }
        // дорожка нулевой ширины (окно сжали) — без деления на ноль
        assert_eq!(slider_transp(100, 100.0, 0.0), 0);
        assert_eq!(slider_transp(101, 100.0, 0.0), 90);
    }
}
