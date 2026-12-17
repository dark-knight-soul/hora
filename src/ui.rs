// Окно настроек Hora.
// Нарисовано вручную (GDI+ для сглаженных фигур, GDI для текста) — без браузерных движков,
// поэтому пока окно открыто, программа занимает всего на несколько мегабайт больше,
// а после закрытия всё освобождается. Каждое действие идёт через тот же код, что и меню в трее.
//
// Что где лежит:
//   theme       — палитры (тёмная, светлая, высокая контрастность), контраст по WCAG, заголовок окна;
//   access      — специальные возможности Windows: контрастность, размер текста, анимации;
//   draw        — «кисть» одного кадра (Ctx): скруглённые фигуры, картинки, текст, области нажатия;
//   icons       — значки и логотип;
//   widgets     — готовые элементы: карточка, кнопка, «таблетки», переключатель, ползунок, сетка 3×3;
//   pages       — общее для разделов; page_* — содержимое каждого раздела;
//   paint       — сборка кадра: буфер, раскладка, боковое меню, вывод на экран;
//   preview     — миниатюры обоев и предпросмотр часов;
//   anim        — поток кадров и плавность (прокрутка, подсветка, переключатели);
//   input       — мышь: наведение, колесо, нажатия, ползунок;
//   focus       — фокус клавиатуры: порядок обхода, стрелки, шаг ползунка (чистая логика);
//   keys        — клавиатура: перевод клавиш Windows в действия и их выполнение;
//   city        — поле ввода и поиск города;
//   placement   — где окно было в прошлый раз;
//   window      — оконная процедура.
// Здесь, в корне, — общие типы, номера элементов и то, что зовёт остальная программа.
mod access;
mod anim;
mod city;
mod draw;
mod focus;
mod icons;
mod input;
mod keys;
mod page_clock;
mod page_live;
mod page_misc;
mod page_monitors;
mod page_topics;
mod page_wallpaper;
mod page_weather;
mod pages;
mod paint;
mod placement;
mod preview;
mod theme;
mod widgets;
mod window;

use crate::app::{with_app, UpdateView};
use crate::config::Config;
use crate::gdip::{self, Gdip};
use crate::util::wide;
use crate::{clock, live, weather};
use city::create_edit;
use icons::Ic;
use placement::{resize_for_dpi, restore_placement};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::path::PathBuf;
use theme::apply_titlebar;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

// ---------------- сообщения и номера элементов ----------------
const WM_MOUSELEAVE_: u32 = 0x02A3;
const T_REFRESH: usize = 1;
const WM_FRAME: u32 = WM_APP + 22; // кадр анимации — приходит в такт обновлению монитора
const WM_SEARCH: u32 = WM_APP + 20; // Enter в поле поиска города
const WM_SEARCH_DONE: u32 = WM_APP + 21; // результаты поиска города

// Номера областей нажатия. Всё, что не занято здесь, — номера команд программы (menu::Command::id),
// поэтому свои номера не должны с ними совпадать (см. тест own_ids_do_not_collide_with_menu).
const NAV: usize = 2000; // +номер страницы (выше всех номеров команд меню)
const CITY_SEARCH: usize = 1000; // кнопка «Найти»
const CITY_PICK: usize = 1001; // +номер найденного города
const CITY_EDIT: usize = 1020; // поле ввода города: мышью не нажимается, но фокус клавиатуры на нём стоит
                               // Ползунок прозрачности подложки. Раньше здесь стояло 1100 — номер команды FavMon(0), и нажатие
                               // на «♥» у миниатюры первого монитора принималось за начало перетаскивания ползунка: кнопка молчала.
const SLIDER_PLATE: usize = 1050;

// ---------------- разделы ----------------
const PAGES: [&str; 8] = [
    "Обои",
    "Категории",
    "Часы",
    "Оформление",
    "Погода",
    "Мониторы",
    "Живые обои",
    "Прочее",
];
// значки разделов и короткие подсказки под заголовком
const PAGE_ICONS: [Ic; 8] = [
    Ic::Image,
    Ic::Grid,
    Ic::Clock,
    Ic::Palette,
    Ic::Cloud,
    Ic::Monitor,
    Ic::Sparkle,
    Ic::Sliders,
];
const PAGE_HINTS: [&str; 8] = [
    "Что ставить на рабочий стол и как часто",
    "Темы картинок — можно отметить несколько",
    "Стиль и поведение часов на рабочем столе",
    "Цвет, размер, положение и шрифты",
    "Виджет погоды на рабочем столе",
    "Где показывать часы и как раскладывать обои",
    "Снег, дождь, звёзды поверх обоев или видео вместо картинки",
    "Автозапуск, тема окна и файлы программы",
];
const P_WEATHER: usize = 4;
const P_MONITORS: usize = 5;
const P_LIVE: usize = 6;
/// «Прочее» — сюда ведёт уведомление о новой версии (его открывают снаружи окна).
pub(crate) const P_MISC: usize = 7;

// ---------------- шрифты интерфейса ----------------
#[derive(Clone, Copy)]
enum F {
    Title,
    H2,
    Body,
    Small,
    Logo,
}

struct Fonts {
    h: [HFONT; 5],
}

impl Fonts {
    fn new(s: f32) -> Fonts {
        // SAFETY: CreateFontW только читает название шрифта (UTF-16 с нулём на конце, строка жива
        // до конца вызова). Описателем шрифта владеет Fonts и удаляет его в Drop.
        let mk = |px: f32, face: &str| unsafe {
            CreateFontW(
                -(px * s).round() as i32,
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET as _,
                OUT_TT_PRECIS as _,
                CLIP_DEFAULT_PRECIS as _,
                CLEARTYPE_QUALITY as _,
                (DEFAULT_PITCH | FF_DONTCARE) as _,
                wide(face).as_ptr(),
            )
        };
        Fonts {
            h: [
                mk(26.0, "Segoe UI Semibold"),
                mk(15.0, "Segoe UI Semibold"),
                mk(14.0, "Segoe UI"),
                mk(12.5, "Segoe UI"),
                mk(20.0, "Segoe UI Semibold"),
            ],
        }
    }
    fn get(&self, f: F) -> HFONT {
        self.h[f as usize]
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        for f in self.h {
            // SAFETY: шрифты создал Fonts::new; каждый удаляется один раз. Пустой описатель DeleteObject не примет.
            unsafe { DeleteObject(f as _) };
        }
    }
}

// ---------------- картинки (миниатюры обоев, предпросмотр часов) ----------------
struct Img {
    w: i32,
    h: i32,
    px: Vec<u32>,
}

/// Миниатюра обоев одного монитора в одном размере.
struct Thumb {
    mon: usize, // номер монитора
    w: i32,
    h: i32,
    img: Img,
}

/// Запас миниатюр обоев (не больше восьми — см. preview::get_thumb).
type Thumbs = Vec<Thumb>;

/// Готовый предпросмотр часов и то, из чего он собран: поменялось хоть что-то — собираем заново.
struct Preview {
    cfg: Config,
    minute: u16, // минута суток, которую показывают часы
    w: i32,
    h: i32,
    weather: String, // погода, попавшая в предпросмотр (как текст — для сравнения)
    img: Img,
}

/// Буфер кадра: картинка в памяти размером с окно. Рисуем в неё, потом одним махом на экран.
#[derive(Clone, Copy)]
struct FrameBuf {
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ, // картинка, которая была в контексте до нашей (вернуть перед удалением)
    w: i32,
    h: i32,
}

/// Замер ровности анимации: по промежуткам между кадрами.
#[derive(Clone, Copy, Default)]
struct Gaps {
    frames: u32,   // сколько кадров
    total_us: u64, // сумма промежутков, мкс
    slow: u32,     // сколько промежутков дольше 25 мс (рывки)
}

/// То из последнего кадра, что может устареть само, без события от программы, — и где оно
/// нарисовано. По таймеру сверяем это с настоящим и перерисовываем только изменившееся.
#[derive(Clone, Copy)]
struct Shown {
    loading: bool,                   // кадр был без данных программы («Загрузка…») — повторить целиком
    mem: u32,                        // показанная цифра памяти, в десятых долях мегабайта
    mem_pill: Option<RECT>,          // где она стоит в боковом меню
    mem_line: Option<RECT>,          // и в карточке «О программе» раздела «Прочее»
    autostart: Option<(bool, RECT)>, // переключатель автозапуска, если он в кадре: что показано и где
    next_min: Option<(u64, RECT)>,   // «Следующие обои через N мин», если строка в кадре: N и где она
}

impl Shown {
    /// Кадра ещё не было: показывать нечего, сверять не с чем.
    const NOTHING: Shown = Shown {
        loading: false,
        mem: 0,
        mem_pill: None,
        mem_line: None,
        autostart: None,
        next_min: None,
    };
}

// ---------------- состояние окна ----------------
struct Snap {
    update: UpdateView,                // обновления: состояние, найденная версия, идёт работа
    videos: Vec<(String, bool, bool)>, // найденные видео: (название, выбрано, из Wallpaper Engine)
    videos_total: usize,               // сколько всего найдено
    live: live::Health,                // живые обои: работают, ждут запуска или запустить не удалось
    fav_count: usize,                  // картинок в избранном
    ban_count: usize,                  // в чёрном списке
    cur_fav: bool,                     // текущие обои в избранном
    can_undo: bool,                    // есть что «вернуть» из последних скрытых
    hotkeys_ok: [bool; 4],             // горячие клавиши зарегистрированы
    mon_favs: Vec<bool>,               // обои монитора в избранном (порядок clock::monitors)
    per_mon: bool,                     // разные обои на нескольких мониторах — кнопки на каждой миниатюре
    weather: Option<weather::Weather>,
    weather_status: String,
    weather_busy: bool,
    cfg: Config,
    status: String,
    status_failed: bool, // status — сообщение об ошибке (обои сменить не удалось)
    current: Vec<PathBuf>,
    last_change: u64,
    cache: PathBuf,
    autostart: bool,
}

impl Snap {
    /// Те же ли это данные, что и в other, — всё, что показывает окно, кроме двух вещей, за которыми
    /// оно следит отдельно и перерисовывает точечно: автозапуска и времени прошлой смены обоев
    /// (от него зависит только число минут до следующей).
    fn same_as(&self, other: &Snap) -> bool {
        // поля перечислены все до одного: добавится новое — компилятор напомнит решить, сравнивать ли его
        let Snap {
            update,
            videos,
            videos_total,
            live,
            fav_count,
            ban_count,
            cur_fav,
            can_undo,
            hotkeys_ok,
            mon_favs,
            per_mon,
            weather,
            weather_status,
            weather_busy,
            cfg,
            status,
            status_failed,
            current,
            last_change: _,
            cache,
            autostart: _,
        } = self;
        *update == other.update
            && *videos == other.videos
            && *videos_total == other.videos_total
            && *live == other.live
            && *fav_count == other.fav_count
            && *ban_count == other.ban_count
            && *cur_fav == other.cur_fav
            && *can_undo == other.can_undo
            && *hotkeys_ok == other.hotkeys_ok
            && *mon_favs == other.mon_favs
            && *per_mon == other.per_mon
            // у погоды нет сравнения — сравниваем её запись текстом (так же делает предпросмотр часов)
            && format!("{weather:?}") == format!("{:?}", other.weather)
            && *weather_status == other.weather_status
            && *weather_busy == other.weather_busy
            && *cfg == other.cfg
            && *status == other.status
            && *status_failed == other.status_failed
            && *current == other.current
            && *cache == other.cache
    }
}

struct State {
    hwnd: HWND,
    page: usize,
    scroll: f32,
    content_h: f32,
    hover: usize,
    hits: Vec<(RECT, usize)>,
    s: f32,     // масштаб, которым нарисован кадр: масштаб экрана × увеличение ради «Размера текста»
    dpi_s: f32, // масштаб экрана (DPI / 96)
    fonts: Fonts,
    fonts_new: bool, // шрифты пересозданы — полю ввода города пора выдать новый
    gp: &'static Gdip,
    buf: Option<FrameBuf>,
    thumbs: Thumbs,
    preview: Option<Preview>,
    shown: Shown,            // что в последнем кадре может устареть само (цифра памяти и т. п.)
    last_snap: Option<Snap>, // данные программы, по которым нарисован последний кадр
    edit: HWND,              // поле ввода города (обычное поле Windows)
    edit_rect: Option<RECT>, // где его показать в этом кадре (None — спрятать)
    search_busy: bool,
    search_status: String,
    search_failed: bool, // search_status — сообщение об ошибке
    results: Vec<weather::City>,
    clock_fonts: clock::FontStore,
    tracking: bool,
    // плавность: прокрутка едет к цели, подсветка плавно появляется/гаснет, раздел «въезжает»
    scroll_target: f32,
    hover_prev: usize,
    hover_t: f32,
    prev_t: f32,
    page_t: f32,
    switch_anim: Option<(usize, f32, bool)>, // переключатель: (id, 0..1, во что переключаемся)
    anim_on: bool,
    anim_last: std::time::Instant,
    frame_prev: Option<std::time::Instant>,
    gaps: Gaps,
    slider_track: Option<(f32, f32)>, // дорожка ползунка в последнем кадре: (x начала, ширина)
    dragging: bool,                   // сейчас тянем ручку ползунка
    pressed: usize,                   // на каком элементе нажали кнопку мыши (0 — ни на каком)
    // клавиатура: фокус помнит номер элемента (а не место в списке) и переживает перерисовку
    focus: usize,            // элемент в фокусе (0 — фокуса ещё нет)
    focus_ring: bool,        // рамка фокуса видна: человек пользуется клавиатурой (мышь её гасит)
    stops: Vec<focus::Stop>, // остановки фокуса последнего кадра — вместе с теми, что за краем окна
    stops_shift: f32,        // на сколько содержимое было сдвинуто в том кадре
    stops_page: usize,       // и какой раздел был открыт
    reveal: bool,            // после кадра подкрутить содержимое, чтобы элемент в фокусе был виден
    slider_unsaved: bool,    // ползунок сдвинули стрелками — сохранить, когда клавишу отпустят
    title_en: bool,          // заголовок окна сейчас английский (язык могли сменить, пока окно открыто)
}

impl State {
    /// Состояние только что созданного окна: первый раздел, ничего не наведено, ничего не движется.
    /// s — масштаб экрана (DPI / 96); увеличение ради крупного текста добавит первый же кадр.
    fn new(hwnd: HWND, s: f32, gp: &'static Gdip) -> State {
        State {
            hwnd,
            page: 0,
            scroll: 0.0,
            content_h: 0.0,
            hover: 0,
            hits: Vec::new(),
            s,
            dpi_s: s,
            fonts: Fonts::new(s),
            fonts_new: false,
            gp,
            buf: None,
            thumbs: Vec::new(),
            preview: None,
            shown: Shown::NOTHING,
            last_snap: None,
            clock_fonts: clock::FontStore::default(),
            tracking: false,
            scroll_target: 0.0,
            hover_prev: 0,
            hover_t: 1.0,
            prev_t: 0.0,
            page_t: 0.0,
            switch_anim: None,
            anim_on: false,
            anim_last: std::time::Instant::now(),
            frame_prev: None,
            gaps: Gaps::default(),
            slider_track: None,
            dragging: false,
            pressed: 0,
            focus: 0,
            focus_ring: false,
            stops: Vec::new(),
            stops_shift: 0.0,
            stops_page: 0,
            reveal: false,
            slider_unsaved: false,
            title_en: crate::i18n::en(),
            edit: std::ptr::null_mut(),
            edit_rect: None,
            search_busy: false,
            search_status: String::new(),
            search_failed: false,
            results: Vec::new(),
        }
    }
}

thread_local! {
    static UI: RefCell<Option<State>> = const { RefCell::new(None) };
    static UI_HWND: Cell<HWND> = const { Cell::new(std::ptr::null_mut()) };
}

/// Открыто ли окно настроек.
pub fn is_open() -> bool {
    !UI_HWND.with(|c| c.get()).is_null()
}

/// Перерисовать окно настроек, если оно открыто (данные программы поменялись).
pub fn refresh() {
    let h = UI_HWND.with(|c| c.get());
    if !h.is_null() {
        // SAFETY: h — наше окно из UI_HWND (обнуляется в WM_DESTROY); для закрытого окна вызов просто не сработает.
        unsafe { InvalidateRect(h, std::ptr::null(), 0) };
    }
}

/// Команду, нажатую в окне, когда программа была занята, выполнили позже (главное окно, по таймеру) —
/// показать её результат так же, как после обычного нажатия.
pub fn command_done(cmd: crate::menu::Command) {
    let h = UI_HWND.with(|c| c.get());
    if !h.is_null() {
        // SAFETY: h — наше окно из UI_HWND (обнуляется в WM_DESTROY), вызов идёт из его потока
        // (окно настроек и главное окно живут в одном потоке).
        unsafe { input::after_command(h, cmd) };
    }
}

/// Обои/фон поменялись — миниатюры надо построить заново.
pub fn bg_changed() {
    UI.with(|u| {
        if let Ok(mut u) = u.try_borrow_mut() {
            if let Some(st) = u.as_mut() {
                st.thumbs.clear();
                st.preview = None;
            }
        }
    });
    refresh();
}

/// Закрыть окно настроек, если оно открыто.
pub fn close() {
    let h = UI_HWND.with(|c| c.get());
    if !h.is_null() {
        // SAFETY: h — наше окно из UI_HWND; вызов из потока окна (close зовёт только главный поток).
        unsafe { DestroyWindow(h) };
    }
}

/// Открыть окно настроек на разделе page.
pub fn open_page(page: usize) {
    open();
    UI.with(|u| {
        if let Some(st) = u.borrow_mut().as_mut() {
            st.page = page.min(PAGES.len() - 1);
            st.scroll = 0.0;
            st.scroll_target = 0.0;
        }
    });
    let h = UI_HWND.with(|c| c.get());
    if !h.is_null() {
        // SAFETY: h — наше окно из UI_HWND; для закрытого окна вызов просто не сработает.
        unsafe { InvalidateRect(h, std::ptr::null(), 0) };
    }
}

/// Открывает окно настроек (или выводит на передний план, если уже открыто).
pub fn open() {
    with_app(|a| {
        a.refresh_lists();
        a.refresh_videos(false);
    });
    // SAFETY: обычное создание окна в главном потоке. Все строки — UTF-16 с нулём на конце и живут
    // до конца своих вызовов; hwnd проверяется на null до первого использования; указатели на
    // локальные переменные (round) передаются вместе с их точным размером.
    unsafe {
        let existing = UI_HWND.with(|c| c.get());
        if !existing.is_null() {
            // свёрнутое — вернуть как было (в том числе развёрнутым); открытое — просто вперёд
            ShowWindow(existing, if IsIconic(existing) != 0 { SW_RESTORE } else { SW_SHOW });
            SetForegroundWindow(existing);
            return;
        }
        let hinst = GetModuleHandleW(std::ptr::null());
        let cls = wide("WallClockSettings");
        register_class(hinst, &cls);
        // WS_THICKFRAME + WS_MAXIMIZEBOX — окно можно растянуть и развернуть на весь экран
        let style = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN;
        let hwnd = CreateWindowExW(
            0,
            cls.as_ptr(),
            title().as_ptr(),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            960,
            660,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return;
        }
        // заголовок окна — под тему; углы окна — скруглённые
        apply_titlebar(hwnd);
        let round: i32 = 2; // DWMWCP_ROUND
        windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute(hwnd, 33, &round as *const i32 as *const c_void, 4);
        let gp = match gdip::get() {
            Ok(gp) => gp,
            Err(e) => {
                crate::util::log(&format!("окно настроек: {e}"));
                DestroyWindow(hwnd);
                // окно не появится — человек должен узнать почему, а не гадать, нажалось ли
                with_app(|a| a.balloon(crate::i18n::tr("Не удалось открыть настройки Hora"), &e));
                return;
            }
        };
        let dpi = windows_sys::Win32::UI::HiDpi::GetDpiForWindow(hwnd).max(96);
        let s = dpi as f32 / 96.0;
        UI.with(|u| *u.borrow_mut() = Some(State::new(hwnd, s, gp)));
        UI_HWND.with(|c| c.set(hwnd));
        crate::clock::set_settings_window_open(true);
        create_edit(hwnd);
        resize_for_dpi(hwnd, dpi);
        let maximized = restore_placement(hwnd, dpi);
        ShowWindow(hwnd, if maximized { SW_SHOWMAXIMIZED } else { SW_SHOWNORMAL });
        SetForegroundWindow(hwnd);
        // раздел «въезжает» сразу при открытии (а если анимации в Windows выключены — сразу стоит на месте);
        // раньше он ждал первого движения мыши над каким-нибудь элементом и до тех пор стоял ниже своего места
        UI.with(|u| {
            if let Some(st) = u.borrow_mut().as_mut() {
                anim::kick(hwnd, st);
            }
        });
        SetTimer(hwnd, T_REFRESH, 2000, None);
    }
}

/// Заголовок окна на языке интерфейса. По нему окно узнают в Alt+Tab, на панели задач и программы
/// экранного доступа: просто «Hora» не говорит, что это за окно.
fn title() -> Vec<u16> {
    wide(crate::i18n::tr("Hora — настройки"))
}

/// Регистрирует класс окна настроек. При повторном открытии класс уже есть — отказ Windows не мешает.
// SAFETY: вызывается из open в главном потоке; cls — строка UTF-16 с нулём на конце, живёт дольше вызова.
unsafe fn register_class(hinst: HINSTANCE, cls: &[u16]) {
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: 0,
        lpfnWndProc: Some(window::proc_),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: LoadIconW(hinst, 1 as _),
        hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
        hbrBackground: std::ptr::null_mut(),
        lpszMenuName: std::ptr::null(),
        lpszClassName: cls.as_ptr(),
        hIconSm: LoadIconW(hinst, 1 as _),
    };
    RegisterClassExW(&wc);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menu::Command;

    /// Все номера команд программы: (первый номер, сколько их подряд).
    fn menu_ranges() -> Vec<(usize, usize)> {
        Command::RANGES.iter().map(|&(_, base, len)| (base, len)).collect()
    }

    /// Номера, которые окно разбирает само: (первый номер, сколько подряд, что это).
    fn own_ranges() -> [(usize, usize, &'static str); 5] {
        [
            (CITY_SEARCH, 1, "search"),
            (CITY_PICK, 10, "city"),
            (CITY_EDIT, 1, "edit"),
            (SLIDER_PLATE, 1, "slider"),
            (NAV, PAGES.len(), "nav"),
        ]
    }

    fn overlap(a: (usize, usize), b: (usize, usize)) -> bool {
        a.0 < b.0 + b.1 && b.0 < a.0 + a.1
    }

    #[test]
    fn own_ids_do_not_collide_with_menu() {
        // всё, что окно не узнало как своё, оно отдаёт в общий разбор команд меню — и наоборот:
        // совпади номера, нажатие на кнопку уйдёт не туда (так было с ползунком и «♥» первого монитора)
        for (start, len, name) in own_ranges() {
            for m in menu_ranges() {
                assert!(
                    !overlap((start, len), m),
                    "номера «{name}» ({start}, {len} шт.) пересекаются с командами меню с {}",
                    m.0
                );
            }
        }
    }

    #[test]
    fn own_ids_do_not_collide_with_each_other() {
        let own = own_ranges();
        for (i, a) in own.iter().enumerate() {
            for b in &own[i + 1..] {
                assert!(!overlap((a.0, a.1), (b.0, b.1)), "«{}» и «{}» делят номера", a.2, b.2);
            }
            assert!(a.0 != 0, "0 значит «ничего не нажато»");
        }
        // разделы — выше всех команд меню: область считается разделом по одному сравнению с NAV
        let top = menu_ranges().iter().map(|m| m.0 + m.1).max().unwrap();
        assert!(NAV >= top, "NAV = {NAV}, а команды меню доходят до {top}");
    }

    #[test]
    fn section_tables_agree() {
        // у каждого раздела — название, значок и подсказка; особые номера указывают на свои разделы
        assert_eq!(
            (PAGES[P_WEATHER], PAGES[P_MONITORS], PAGES[P_LIVE]),
            ("Погода", "Мониторы", "Живые обои")
        );
        assert!(PAGES.iter().chain(PAGE_HINTS.iter()).all(|s| !s.is_empty()));
        for (i, a) in PAGES.iter().enumerate() {
            assert!(!PAGES[i + 1..].contains(a), "раздел «{a}» назван дважды");
        }
        for (i, a) in PAGE_ICONS.iter().enumerate() {
            assert!(!PAGE_ICONS[i + 1..].contains(a), "значок раздела №{i} повторяется");
        }
    }

    #[test]
    fn fonts_grow_with_the_scale() {
        // высота шрифта в точках экрана = размер из макета × масштаб
        let height = |f: &Fonts, which: F| -> i32 {
            // SAFETY: LOGFONTW — простая структура из чисел (нули корректны); GetObjectW пишет в неё
            // не больше её размера, переданного вторым параметром.
            unsafe {
                let mut lf: LOGFONTW = std::mem::zeroed();
                let n = GetObjectW(
                    f.get(which) as _,
                    std::mem::size_of::<LOGFONTW>() as i32,
                    &mut lf as *mut LOGFONTW as *mut c_void,
                );
                assert!(n > 0, "шрифт создан");
                -lf.lfHeight
            }
        };
        let (one, two) = (Fonts::new(1.0), Fonts::new(2.0));
        assert_eq!(
            (
                height(&one, F::Title),
                height(&one, F::H2),
                height(&one, F::Body),
                height(&one, F::Logo)
            ),
            (26, 15, 14, 20)
        );
        assert_eq!(
            (height(&two, F::Title), height(&two, F::Body), height(&two, F::Small)),
            (52, 28, 25)
        );
        assert_eq!(height(&one, F::Small), 13, "12,5 округляется до целой точки");
    }

    #[test]
    fn settings_window_is_closed_until_opened() {
        // в потоке теста окно никто не открывал: запросы к нему ничего не делают и не падают
        assert!(!is_open());
        refresh();
        bg_changed();
        close();
        assert!(!is_open());
    }
}
