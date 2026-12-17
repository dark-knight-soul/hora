// Большие часы на рабочем столе.
// Окно встраивается в рабочий стол между картинкой обоев и иконками (как у Wallpaper Engine),
// поэтому не мешает кликам, не перекрывает иконки и не пропадает по Win+D.
// Перерисовка — раз в минуту (или раз в секунду, если включены секунды); остальное время программа спит.
//
// Как устроен модуль:
//   text           — что написать: время, дата, день недели, «время словами»
//   styles         — стили часов: какие строки, каким шрифтом и какого размера
//   weather_widget — виджет погоды (раскладывается и рисуется тем же кодом, что и часы)
//   fonts          — встроенные шрифты и замер строк
//   layout         — расстановка строк: столбик, «слева | справа», под циферблатом
//   compose        — отрисовка в память: текст → маска → сглаживание → тень → готовый кадр
//   raster         — работа с точками: размытие, обводка, свечение, тень, цвет
//   dial           — стрелочный циферблат
//   plate          — подложка «матовое стекло» и сборка слоя (подложка + кадр)
//   place          — где поставить часы на мониторе
//   monitors       — список мониторов и выбор, на каких показывать
//   desktop        — встраивание окна в рабочий стол (под иконки)
//   paint          — окно часов: что и как оно рисует
//   anim           — анимация смены обоев
//   window         — Clock: создание и жизнь окон
//   render         — Clock: перерисовка часов и погоды
//   time           — текущее время и пауза до следующей перерисовки
//   render_test    — режим проверки дизайна (картинка в файл)

mod anim;
mod compose;
mod desktop;
mod dial;
mod fonts;
mod layout;
mod monitors;
mod paint;
mod place;
mod plate;
mod raster;
mod render;
mod render_test;
mod styles;
mod text;
mod time;
mod weather_widget;
mod window;

pub use anim::Anim;
// Наружу отдаём только то, что снаружи действительно называют по имени. Остальные типы из сигнатур
// этих функций (например, plate::BgReader) остаются внутри модуля: понадобятся — добавить сюда.
pub use compose::{compose, compose_weather, Frame};
pub use fonts::FontStore;
pub use monitors::{clock_targets, monitors, primary_monitor, weather_targets, Mon};
pub use place::{place, place_at};
pub use plate::{make_layer, split_of, Plate};
pub(crate) use render::set_settings_window_open;
pub use render_test::render_test;
pub use time::ms_to_next_tick;
pub use window::Clock;

/// Время в том виде, в каком его отдаёт Windows (год, месяц, день недели, часы, минуты, секунды).
pub type SysTime = windows_sys::Win32::Foundation::SYSTEMTIME;
