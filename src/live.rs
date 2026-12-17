// Живые обои: эффекты (снег, дождь, звёзды, листопад, светлячки) и видео вместо картинки.
//
// Рисует видеокарта, и всё это — в отдельном процессе (Hora.exe --live), который живёт, только пока
// режим включён. Процесс рисует кадры в общие «поверхности композиции» (по одной на монитор) и передаёт
// главной программе их ключи. Главная программа кладёт поверхность слоем поверх своего окна часов:
// в режиме «эффекты» слой прозрачный — под ним видны обычные обои и часы; в режиме «видео» непрозрачный:
// кадр видео + часы и погода поверх. (Подключиться к чужому окну напрямую Windows не разрешает.)
// Кадры не рисуются, когда рабочего стола не видно (окно на весь экран, заблокированный экран, батарея).
//
// Как устроен модуль:
//   host      — главная программа: запуск процесса, отправка настроек, показ присланных поверхностей (Live)
//   proto     — обмен между процессами: сообщения с настройками и строки новостей
//   child     — сам процесс живых обоев: приём настроек и цикл рисования
//   render    — устройства видеокарты, вывод на мониторы, кадры видео и эффектов
//   video     — проигрыватель видео (Media Foundation)
//   particles — эффекты-частицы
//   desktop   — видно ли рабочий стол (какие мониторы закрыты окнами, блокировка, батарея)
//   scan      — поиск видео в своей папке и в Wallpaper Engine

mod child;
mod desktop;
mod host;
mod particles;
mod proto;
mod render;
mod scan;
mod video;

use std::path::PathBuf;
use std::sync::Arc;

pub use child::child_main;
pub(crate) use desktop::covered_monitors;
pub use host::{Health, Live};
pub use scan::{scan, VideoItem};

/// Прямоугольник на экране: left, top, right, bottom.
pub(crate) type Rect4 = (i32, i32, i32, i32);
/// Окно монитора и его место на экране.
pub(crate) type MonWin = (isize, Rect4);

/// Сообщение главному окну: у процесса живых обоев новости (см. Live::pump).
pub const WM_LIVE: u32 = 0x8000 + 40;

// ---------------- что показывать (приходит из главного потока) ----------------

#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(u8)]
pub enum Effect {
    None = 0,
    Snow,
    Rain,
    Stars,
    Leaves,
    Fireflies,
}

#[derive(Clone, PartialEq)]
pub enum Mode {
    Off,
    Effects(Effect),
    Video(PathBuf),
}

#[derive(Clone, PartialEq)]
pub struct Settings {
    pub mode: Mode,
    pub density: u32,        // 1 мало, 2 средне, 3 много
    pub span: bool,          // одно видео на все мониторы (как «единые» обои)
    pub pause_battery: bool, // не рисовать от батареи
}

/// Картинка поверх видео (часы или погода): премультиплицированные пиксели и место внутри окна.
#[derive(Clone)]
pub struct Layer {
    pub px: Arc<Vec<u32>>,
    pub rect: (i32, i32, i32, i32), // left, top, right, bottom
    pub opacity: f32,
}

/// Окно часов на одном мониторе.
#[derive(Clone)]
pub struct Face {
    pub hwnd: isize,
    pub rect: (i32, i32, i32, i32), // монитор на экране
    pub layers: Vec<Layer>,         // только в режиме видео
}
