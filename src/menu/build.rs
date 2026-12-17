// Меню значка в трее: сборка (по подменю) и показ.
use super::ids::{Command, MON_MENU_MAX};
use super::labels::{
    ANIMS, ANIM_SPEEDS, BACKDROPS, CLOCK_MONS, COLORS, FAV_MIXES, FONTS, FONTS2, INTERVALS, LANGS, LIVE_EFFECTS, LIVE_MODES,
};
use super::labels::{OPACITIES, POSITIONS, SCALES, SOURCES, STYLES, UI_LANGS, WALL_MODES};
use crate::app::{with_app, App};
use crate::autostart::autostart_enabled;
use crate::config::{self, Config, LiveMode, Position, Style};
use crate::i18n::tr;
use crate::util::wide;
use crate::{clock, i18n, wallpaper};
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, HBITMAP};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

// ---------------- кирпичики ----------------

/// Новое пустое меню. Уничтожает его show_menu (DestroyMenu) — вместе со всеми вложенными.
fn popup() -> HMENU {
    // SAFETY: CreatePopupMenu ничего не принимает; при ошибке вернёт null, и остальные вызовы меню просто не сработают.
    unsafe { CreatePopupMenu() }
}

/// Пункт меню с командой. Windows запоминает у пункта номер команды (`Command::id`) и вернёт его,
/// когда пункт выберут, — обратно в команду его переводит show_menu.
fn add(menu: HMENU, cmd: Command, text: &str, checked: bool) {
    let flags = MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED };
    // SAFETY: строка заканчивается нулём (util::wide) и живёт до конца вызова — меню копирует её себе.
    unsafe { AppendMenuW(menu, flags, cmd.id(), wide(text).as_ptr()) };
}

fn sep(menu: HMENU) {
    // SAFETY: разделителю текст не нужен — null здесь разрешён.
    unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null()) };
}

fn sub(menu: HMENU, child: HMENU, text: &str) {
    // SAFETY: для MF_POPUP вместо номера передаётся описатель вложенного меню; строка с нулём на конце жива весь вызов.
    unsafe { AppendMenuW(menu, MF_POPUP, child as usize, wide(text).as_ptr()) };
}

/// Серая строка-подпись без команды (номер 0).
fn add_note(menu: HMENU, text: &str, checked: bool) {
    let flags = MF_STRING | MF_GRAYED | if checked { MF_CHECKED } else { MF_UNCHECKED };
    // SAFETY: строка заканчивается нулём и живёт до конца вызова.
    unsafe { AppendMenuW(menu, flags, 0, wide(text).as_ptr()) };
}

/// Пункты из списка (значение, подпись): команда строки i — `cmd(i)`; галочка там, где checked вернёт true.
fn add_list<V>(menu: HMENU, cmd: fn(usize) -> Command, items: &[(V, &str)], checked: impl Fn(&V) -> bool) {
    for (i, (v, t)) in items.iter().enumerate() {
        add(menu, cmd(i), tr(t), checked(v));
    }
}

/// Подменю целиком из одного списка.
fn list_menu<V>(cmd: fn(usize) -> Command, items: &[(V, &str)], checked: impl Fn(&V) -> bool) -> HMENU {
    let m = popup();
    add_list(m, cmd, items, checked);
    m
}

/// Подменю из чисел с процентами («75%»).
fn percent_menu(cmd: fn(usize) -> Command, values: &[u32], current: u32) -> HMENU {
    let m = popup();
    for (i, v) in values.iter().enumerate() {
        add(m, cmd(i), &format!("{v}%"), current == *v);
    }
    m
}

/// Квадратик-образец цвета для пункта меню. Возвращает картинку, её нужно удалить после закрытия меню.
fn swatch(menu: HMENU, cmd: Command, color: u32) -> HBITMAP {
    // SAFETY: BITMAPINFO и MENUITEMINFOW — структуры из чисел и указателей, нулевое заполнение для них допустимо.
    // CreateDIBSection при успехе отдаёт в `bits` память картинки n×n точек по 32 бита — ровно n·n чисел u32,
    // она живёт, пока жива картинка (её удаляет show_menu после закрытия меню); при неудаче (null) выходим раньше,
    // чем трогаем `bits`. Срез `px` дальше этой функции не уходит.
    unsafe {
        let n = 16i32;
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = n;
        bi.bmiHeader.biHeight = -n;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let bmp = CreateDIBSection(std::ptr::null_mut(), &bi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        if bmp.is_null() {
            return bmp;
        }
        let px = std::slice::from_raw_parts_mut(bits as *mut u32, (n * n) as usize);
        for y in 0..n {
            for x in 0..n {
                let edge = x == 1 || y == 1 || x == n - 2 || y == n - 2;
                let inside = x >= 1 && y >= 1 && x <= n - 2 && y <= n - 2;
                let c = if color == config::COLOR_AUTO {
                    // «авто»: половина белая, половина тёмная
                    if x + y < n {
                        0xFFFFFF
                    } else {
                        0x1C1E22
                    }
                } else {
                    color
                };
                px[(y * n + x) as usize] = if !inside {
                    0
                } else if edge {
                    0xFF80_8080
                } else {
                    0xFF00_0000 | c
                };
            }
        }
        let mut mi: MENUITEMINFOW = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MENUITEMINFOW>() as u32;
        mi.fMask = MIIM_BITMAP;
        mi.hbmpItem = bmp;
        SetMenuItemInfoW(menu, cmd.id() as u32, 0, &mi);
        bmp
    }
}

/// «Монитор 2 · 1920×1080 (основной)»
fn mon_label(i: usize, r: &RECT) -> String {
    mon_label_in(i18n::en(), i, r)
}

/// Подпись монитора на заданном языке (en — английский). Основной монитор — тот, чей угол в точке (0, 0).
fn mon_label_in(en: bool, i: usize, r: &RECT) -> String {
    let primary = r.left == 0 && r.top == 0;
    if en {
        format!(
            "Monitor {} · {}×{}{}",
            i + 1,
            r.right - r.left,
            r.bottom - r.top,
            if primary { " (main)" } else { "" }
        )
    } else {
        format!(
            "Монитор {} · {}×{}{}",
            i + 1,
            r.right - r.left,
            r.bottom - r.top,
            if primary { " (основной)" } else { "" }
        )
    }
}

// ---------------- меню целиком ----------------

/// Собрать меню значка в трее. В `bitmaps` складываются картинки-образцы цвета — их удаляют после закрытия меню.
fn build_menu(a: &App, bitmaps: &mut Vec<HBITMAP>) -> HMENU {
    let c = &a.cfg;
    let mon_count = clock::monitors().len();
    let m = popup();
    add(m, Command::Settings, tr("Открыть Hora"), false);
    // SAFETY: только числа и описатель меню, которое мы сами создали строкой выше.
    unsafe { SetMenuDefaultItem(m, Command::Settings.id() as u32, 0) };
    sep(m);
    if let Some(r) = a.update_available() {
        let s = if i18n::en() {
            format!("Update to {}", r.version)
        } else {
            format!("Обновить до {}", r.version)
        };
        add(m, Command::UpdateNow, &s, false);
        sep(m);
    }
    add(m, Command::Next, tr("Следующие обои"), false);
    add_fav_ban(m, a);
    if a.can_undo_ban() {
        add(m, Command::BanUndo, tr("Вернуть последние скрытые"), false);
    }
    add(m, Command::Pause, tr("Пауза автосмены"), c.paused);
    sub(
        m,
        list_menu(Command::Interval, &INTERVALS, |v| c.interval_min == *v),
        tr("Менять каждые"),
    );
    sub(m, list_menu(Command::Source, &SOURCES, |v| c.source == *v), tr("Откуда брать обои"));
    sub(m, menu_fav_mix(c), tr("Показывать избранное"));
    sub(m, menu_live(c), tr("Живые обои"));
    sub(m, menu_topics(c), &topics_title(c));
    if mon_count > 1 {
        sub(
            m,
            list_menu(Command::WallMode, &WALL_MODES, |v| c.wall_mode == *v),
            tr("Обои на мониторах"),
        );
    }
    sub(m, menu_anim(c), tr("Анимация смены"));
    add(m, Command::Save, tr("Сохранить текущие в мою папку"), false);
    sep(m);
    sub(m, menu_clock(c, mon_count, bitmaps), tr("Часы"));
    sub(m, menu_weather(c), &weather_title(c));
    sep(m);
    sub(m, list_menu(Command::UiLang, &UI_LANGS, |v| c.ui_lang == *v), "Язык / Language");
    add(m, Command::UpdateCheck, tr("Проверить обновления"), false);
    add(m, Command::Config, tr("Все настройки (config.ini)"), false);
    add(m, Command::Folder, tr("Открыть мою папку с обоями"), false);
    add(m, Command::Autostart, tr("Запускать вместе с Windows"), autostart_enabled());
    if !a.status().text().is_empty() {
        sep(m);
        let s: String = a.status().text().chars().take(70).collect();
        add_note(m, &s, false);
    }
    sep(m);
    add(m, Command::Exit, tr("Выход"), false);
    m
}

/// «В избранное» и «Больше не показывать»: обычные пункты или, если на мониторах разные обои, подменю с выбором экрана.
fn add_fav_ban(m: HMENU, a: &App) {
    let fav = a.current_is_fav();
    if a.per_monitor() {
        // несколько мониторов с разными обоями — выбираем, про какой экран речь
        let mf = popup();
        let mb = popup();
        for (i, mon) in a.mon_walls().iter().enumerate().take(MON_MENU_MAX) {
            let label = mon_label(i, &mon.rect);
            let f = mon.file.as_ref().map(|p| a.is_fav(p)).unwrap_or(false);
            add(mf, Command::FavMon(i), &label, f);
            add(mb, Command::BanMon(i), &label, false);
        }
        sep(mf);
        add(mf, Command::Fav, tr("Все экраны"), fav);
        sep(mb);
        add(mb, Command::Ban, tr("Все экраны"), false);
        sub(m, mf, tr("В избранное"));
        sub(m, mb, tr("Больше не показывать"));
    } else {
        add(
            m,
            Command::Fav,
            if fav {
                tr("В избранном (нажмите, чтобы убрать)")
            } else {
                tr("В избранное")
            },
            fav,
        );
        add(m, Command::Ban, tr("Больше не показывать эти обои"), false);
    }
}

fn menu_fav_mix(c: &Config) -> HMENU {
    let m = list_menu(Command::FavMix, &FAV_MIXES, |v| c.favorites_mix == *v);
    sep(m);
    add(m, Command::FavDir, tr("Открыть папку избранного"), false);
    add(m, Command::BanOpen, tr("Открыть список скрытых"), false);
    m
}

fn menu_live(c: &Config) -> HMENU {
    let m = list_menu(Command::Live, &LIVE_MODES, |v| c.live == *v);
    sep(m);
    add_list(m, Command::LiveEffect, &LIVE_EFFECTS, |v| {
        c.live == LiveMode::Effects && c.live_effect == *v
    });
    sep(m);
    add(m, Command::VideoNext, tr("Следующее видео"), false);
    add(m, Command::VideoDir, tr("Открыть папку с видео"), false);
    m
}

/// Категории: можно отметить несколько — каждый раз берётся случайная из отмеченных.
fn menu_topics(c: &Config) -> HMENU {
    let m = popup();
    let chosen: Vec<&str> = c.topics.split(',').filter(|s| !s.is_empty()).collect();
    add(
        m,
        Command::TopicAny,
        tr("Любые (популярное)"),
        chosen.is_empty() && c.query.trim().is_empty(),
    );
    if chosen.is_empty() && !c.query.trim().is_empty() {
        let query = c.query.trim();
        let s = if i18n::en() {
            format!("Custom query: {query}")
        } else {
            format!("Свой запрос: {query}")
        };
        add_note(m, &s.chars().take(50).collect::<String>(), true);
    }
    sep(m);
    for (i, t) in wallpaper::TOPICS.iter().enumerate() {
        add(m, Command::Topic(i), tr(t.title()), chosen.contains(&t.id()));
    }
    sep(m);
    add(m, Command::SchedOn, tr("По времени суток (расписание)"), c.schedule);
    m
}

/// Заголовок подменю категорий: сколько отмечено (а если одна — какая).
fn topics_title(c: &Config) -> String {
    let en = i18n::en();
    match c.topics.split(',').filter(|s| !s.is_empty()).count() {
        0 => tr("Категории обоев").to_string(),
        1 => {
            let name = wallpaper::selected_topics(&c.topics).first().map(|t| tr(t.title())).unwrap_or("");
            if en {
                format!("Wallpaper categories: {name}")
            } else {
                format!("Категории обоев: {name}")
            }
        }
        n => {
            if en {
                format!("Wallpaper categories: {n} selected")
            } else {
                format!("Категории обоев: выбрано {n}")
            }
        }
    }
}

fn menu_anim(c: &Config) -> HMENU {
    let m = list_menu(Command::Anim, &ANIMS, |v| c.anim == *v);
    sep(m);
    add_list(m, Command::AnimSpeed, &ANIM_SPEEDS, |v| c.anim_ms == *v);
    m
}

fn menu_clock(c: &Config, mon_count: usize, bitmaps: &mut Vec<HBITMAP>) -> HMENU {
    let m = popup();
    add(m, Command::ClockOn, tr("Показывать часы"), c.clock);
    if mon_count > 1 {
        sub(
            m,
            list_menu(Command::ClockMon, &CLOCK_MONS, |v| c.clock_monitor == *v),
            tr("На каком мониторе"),
        );
    }
    sep(m);
    add_list(m, Command::Style, &STYLES, |v| c.style == *v);
    sep(m);
    add(m, Command::Seconds, tr("Секунды"), c.seconds);
    add(m, Command::H24, tr("24-часовой формат"), c.is_24h());
    add(m, Command::Shadow, tr("Тень под текстом"), c.shadow);
    if c.style == Style::Pixel {
        add(m, Command::Glow, tr("Свечение точек"), c.pixel_glow);
    }
    if c.style.is_pixel_font() {
        add(m, Command::Blink, tr("Мигающее двоеточие"), c.blink_colon);
    }
    sub(
        m,
        list_menu(Command::Backdrop, &BACKDROPS, |v| c.backdrop == *v),
        tr("Подложка (матовое стекло)"),
    );
    sep(m);
    add_list(m, Command::Lang, &LANGS, |v| c.lang == *v);
    sep(m);
    // положение отмечено, только пока часы не сдвигали вручную (у «по центру» свой обычный сдвиг −4)
    let at = |v: &Position| c.position == *v && c.offset_x == 0 && (c.offset_y == 0 || (*v == Position::Center && c.offset_y == -4));
    sub(m, list_menu(Command::Pos, &POSITIONS, at), tr("Положение"));
    sub(m, percent_menu(Command::Scale, &SCALES, c.scale), tr("Размер"));
    sep(m);
    sub(m, menu_colors(c, bitmaps), tr("Цвет"));
    sub(m, percent_menu(Command::Opacity, &OPACITIES, c.opacity), tr("Непрозрачность"));
    sub(m, menu_fonts(c), tr("Шрифт времени"));
    let cur2 = if c.font2.is_empty() { "auto" } else { c.font2.as_str() };
    sub(
        m,
        list_menu(Command::Font2, &FONTS2, |v| cur2.eq_ignore_ascii_case(v)),
        tr("Шрифт подписей"),
    );
    m
}

fn menu_colors(c: &Config, bitmaps: &mut Vec<HBITMAP>) -> HMENU {
    let m = popup();
    for (i, (v, t)) in COLORS.iter().enumerate() {
        add(m, Command::Color(i), tr(t), c.color == *v);
        bitmaps.push(swatch(m, Command::Color(i), *v));
        if i == 0 {
            sep(m);
        }
    }
    m
}

fn menu_fonts(c: &Config) -> HMENU {
    let m = popup();
    let cur = if c.font.is_empty() { "auto" } else { c.font.as_str() };
    for (i, (v, t)) in FONTS.iter().enumerate() {
        if v.is_empty() {
            sep(m);
        } else {
            add(m, Command::Font(i), tr(t), cur.eq_ignore_ascii_case(v));
        }
    }
    m
}

fn menu_weather(c: &Config) -> HMENU {
    let m = popup();
    add(m, Command::WeatherOn, tr("Показывать погоду"), c.weather);
    add(m, Command::WeatherRefresh, tr("Обновить сейчас"), false);
    if c.weather_city.is_empty() {
        add(m, Command::Settings, tr("Выбрать город…"), false);
    }
    m
}

/// Заголовок подменю погоды: с названием города, если он выбран.
fn weather_title(c: &Config) -> String {
    if c.weather_city.is_empty() {
        return tr("Погода").to_string();
    }
    let city = c.weather_city.split(',').next().unwrap_or("");
    if i18n::en() {
        format!("Weather: {city}")
    } else {
        format!("Погода: {city}")
    }
}

/// Чем закончился показ меню.
#[derive(Debug, PartialEq)]
pub(crate) enum MenuPick {
    /// Выбран пункт — вот его команда.
    Command(Command),
    /// Меню закрыли, ничего не выбрав.
    Nothing,
    /// Меню не показано: состояние программы занято, собрать его не из чего. Стоит повторить чуть позже.
    Busy,
}

/// Показать меню у курсора и сказать, что в нём выбрали. Саму команду выполняет тот, кто звал
/// (winproc): ему же решать, что делать, если состояние программы в этот миг занято.
pub(crate) fn show_menu(hwnd: HWND) -> MenuPick {
    let mut bitmaps = Vec::new();
    let Some(menu) = with_app(|a| build_menu(a, &mut bitmaps)) else {
        return MenuPick::Busy;
    };
    // SAFETY: `menu` и картинки в `bitmaps` только что созданы build_menu и больше никому не отданы — здесь же
    // они и уничтожаются, по одному разу. GetCursorPos пишет в свою структуру; TrackPopupMenu с null вместо
    // прямоугольника — разрешённый вызов. hwnd — наше главное окно (его передала оконная процедура).
    let cmd = unsafe {
        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        let c = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
            pt.x,
            pt.y,
            0,
            hwnd,
            std::ptr::null(),
        );
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
        for b in bitmaps {
            DeleteObject(b as _);
        }
        c as usize
    };
    picked(cmd)
}

/// Что выбрали в меню — по числу, которое вернула Windows: 0 — меню закрыли, ничего не выбрав;
/// других номеров, кроме команд, в меню нет.
fn picked(id: usize) -> MenuPick {
    Command::from_id(id).map_or(MenuPick::Nothing, MenuPick::Command)
}

#[cfg(test)]
mod tests {
    use super::{mon_label_in, picked, Command, MenuPick};
    use windows_sys::Win32::Foundation::RECT;

    #[test]
    fn menu_answer_becomes_a_command() {
        assert_eq!(picked(0), MenuPick::Nothing, "меню закрыли щелчком мимо");
        assert_eq!(picked(Command::Next.id()), MenuPick::Command(Command::Next));
        assert_eq!(picked(Command::Interval(3).id()), MenuPick::Command(Command::Interval(3)));
        // чужое число (в меню таких нет) — как «ничего не выбрано», а не случайная команда
        assert_eq!(picked(7), MenuPick::Nothing);
    }

    // подпись монитора в меню: номер с единицы, размер, пометка основного
    #[test]
    fn monitor_labels() {
        let main = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        assert_eq!(mon_label_in(false, 0, &main), "Монитор 1 · 1920×1080 (основной)");
        assert_eq!(mon_label_in(true, 0, &main), "Monitor 1 · 1920×1080 (main)");
        // второй монитор слева от основного: координаты отрицательные, размер считается правильно
        let left = RECT {
            left: -2560,
            top: -200,
            right: 0,
            bottom: 1240,
        };
        assert_eq!(mon_label_in(false, 1, &left), "Монитор 2 · 2560×1440");
        assert_eq!(mon_label_in(true, 1, &left), "Monitor 2 · 2560×1440");
        // монитор над основным: левый край тоже 0, но это не основной
        let above = RECT {
            left: 0,
            top: -1080,
            right: 1920,
            bottom: 0,
        };
        assert_eq!(mon_label_in(false, 2, &above), "Монитор 3 · 1920×1080");
    }
}
