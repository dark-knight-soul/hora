// GDI+ для всей программы: одна таблица функций из gdiplus.dll.
//
// GDI+ рисует сглаженные фигуры (окно настроек) и раскладывает JPG/PNG/BMP (фон под часами).
// Библиотеку не вписываем в импорт exe, а подключаем по требованию: пока не открыто окно настроек
// и не собирается фон, она не загружена и память не занимает.
//
// Правила, которые здесь держим:
//   - библиотека берётся только из System32 (util::load_system_dll) — защита от подмены DLL;
//   - GDI+ запускает util::gdiplus() — один раз на всю программу;
//   - ничего не выгружается: повторные запуск и выгрузка GDI+ из разных потоков приводили
//     к зависанию. Поэтому таблица живёт до конца работы программы, а FreeLibrary нет вовсе.
use crate::util;
use std::ffi::c_void;
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::Graphics::Gdi::HDC;
use windows_sys::Win32::System::LibraryLoader::GetProcAddress;

/// Любой объект GDI+ (холст, кисть, перо, путь, картинка). Что внутри — знает только сама GDI+.
pub type G = *mut c_void;

/// В таком виде адрес функции отдаёт GetProcAddress: настоящих параметров он не знает.
type RawProc = unsafe extern "system" fn() -> isize;

// Описывает таблицу одной строкой на функцию: поле, имя в gdiplus.dll и параметры.
// Из этого получаются и структура Gdip, и её заполнение — типы записаны один раз,
// поэтому поле и приведение адреса не могут разойтись. Все функции GDI+ возвращают
// код ошибки (0 — успех).
macro_rules! table {
    ($( $(#[$doc:meta])* $field:ident = $name:literal ($($arg:ty),*); )*) => {
        /// Функции GDI+ (плоский API). Указатели верны, пока загружена gdiplus.dll, — то есть всегда.
        pub struct Gdip {
            $( $(#[$doc])* pub $field: unsafe extern "system" fn($($arg),*) -> i32, )*
        }

        impl Gdip {
            /// Находит в библиотеке все нужные функции; не хватает хотя бы одной — ошибка с её именем.
            ///
            // SAFETY (для вызывающего): `lib` — загруженная gdiplus.dll, которую никто не выгрузит.
            // Тогда найденные адреса остаются верными навсегда. Приведение типа корректно, потому что
            // параметры каждой функции списаны с её объявления в заголовке GDI+ (gdiplusflat.h):
            // соглашение о вызове одно и то же (system), а размеры указателей на функции равны.
            unsafe fn bind(lib: HMODULE) -> Result<Gdip, String> {
                Ok(Gdip {
                    $( $field: match GetProcAddress(lib, concat!($name, "\0").as_ptr()) {
                        Some(f) => std::mem::transmute::<RawProc, unsafe extern "system" fn($($arg),*) -> i32>(f),
                        None => return Err(concat!("нет функции ", $name).to_string()),
                    }, )*
                })
            }
        }
    };
}

table! {
    // --- холст ---
    /// Холст для рисования в контексте устройства GDI.
    from_hdc = "GdipCreateFromHDC"(HDC, *mut G);
    del_graphics = "GdipDeleteGraphics"(G);
    /// Сглаживание краёв фигур (4 — AntiAlias).
    smoothing = "GdipSetSmoothingMode"(G, i32);
    /// Способ масштабирования картинок (5 — как есть, 7 — бикубический высокого качества).
    interp = "GdipSetInterpolationMode"(G, i32);
    /// Куда «прикладывается» центр точки (2 — высокое качество, без сдвига на полточки).
    pixel_offset = "GdipSetPixelOffsetMode"(G, i32);
    /// Ограничить рисование контуром (последний параметр — как совместить с прежним ограничением).
    clip_path = "GdipSetClipPath"(G, G, i32);
    reset_clip = "GdipResetClip"(G);

    // --- кисти и перья ---
    /// Кисть сплошного цвета (0xAARRGGBB).
    solid = "GdipCreateSolidFill"(u32, *mut G);
    del_brush = "GdipDeleteBrush"(G);
    /// Перо: цвет, толщина, единицы измерения (2 — точки экрана).
    pen = "GdipCreatePen1"(u32, f32, i32, *mut G);
    del_pen = "GdipDeletePen"(G);
    pen_start_cap = "GdipSetPenStartCap"(G, i32);
    pen_end_cap = "GdipSetPenEndCap"(G, i32);
    pen_join = "GdipSetPenLineJoin"(G, i32);

    // --- контуры ---
    /// Пустой контур (параметр — правило заливки, 0 — чередование).
    path = "GdipCreatePath"(i32, *mut G);
    del_path = "GdipDeletePath"(G);
    start_figure = "GdipStartPathFigure"(G);
    /// Замкнуть текущую фигуру контура.
    close = "GdipClosePathFigure"(G);
    /// Дуга эллипса, вписанного в прямоугольник: x, y, ширина, высота, начальный угол, размах.
    arc = "GdipAddPathArc"(G, f32, f32, f32, f32, f32, f32);
    ellipse = "GdipAddPathEllipse"(G, f32, f32, f32, f32);
    add_line = "GdipAddPathLine"(G, f32, f32, f32, f32);
    /// Залить контур: холст, кисть, контур.
    fill_path = "GdipFillPath"(G, G, G);
    /// Обвести контур: холст, перо, контур.
    draw_path = "GdipDrawPath"(G, G, G);

    // --- картинки ---
    /// Картинка поверх готовых точек в памяти: ширина, высота, длина строки в байтах, формат, точки.
    /// Точки не копируются — буфер должен жить, пока жива картинка.
    bitmap = "GdipCreateBitmapFromScan0"(i32, i32, i32, i32, *mut u8, *mut G);
    /// Картинка из файла (JPG, PNG, BMP…); путь — строка UTF-16 с нулём на конце.
    image_from_file = "GdipCreateBitmapFromFile"(*const u16, *mut G);
    image_width = "GdipGetImageWidth"(G, *mut u32);
    image_height = "GdipGetImageHeight"(G, *mut u32);
    del_image = "GdipDisposeImage"(G);
    /// Нарисовать картинку целиком в прямоугольник x, y, ширина, высота.
    draw_image = "GdipDrawImageRect"(G, G, f32, f32, f32, f32);
    /// Нарисовать часть картинки: куда (x, y, ширина, высота), откуда (x, y, ширина, высота),
    /// единицы (2 — точки), правила для краёв, затем два неиспользуемых параметра отмены.
    draw_image_part = "GdipDrawImageRectRectI"(G, G, i32, i32, i32, i32, i32, i32, i32, i32, i32, G, *mut c_void, *mut c_void);
    /// Правила рисования картинки (нам нужны только правила для краёв).
    attr_new = "GdipCreateImageAttributes"(*mut G);
    /// Что считать «за краем» картинки: режим, цвет, обрезать ли.
    attr_wrap = "GdipSetImageAttributesWrapMode"(G, i32, u32, i32);
    del_attr = "GdipDisposeImageAttributes"(G);
}

/// Таблица функций GDI+. При первом обращении загружает gdiplus.dll и запускает GDI+;
/// дальше отдаёт уже готовую. Ошибка — текст для журнала (нет библиотеки, нет функции, не запустилась).
///
/// Неудачу не запоминаем: следующий вызов попробует ещё раз (так же вело себя и прежнее
/// подключение — каждый раз заново).
pub fn get() -> Result<&'static Gdip, String> {
    static TABLE: OnceLock<Gdip> = OnceLock::new();
    if let Some(t) = TABLE.get() {
        return Ok(t);
    }
    let lib = util::load_system_dll("gdiplus.dll");
    if lib.is_null() {
        return Err("нет gdiplus.dll".into());
    }
    // SAFETY: lib — только что загруженная gdiplus.dll; мы её нигде не выгружаем (FreeLibrary для неё
    // в программе нет), так что условие Gdip::bind выполнено.
    let table = unsafe { Gdip::bind(lib) }?;
    // GDI+ запускается один раз на всю программу (см. util::gdiplus)
    if !util::gdiplus() {
        return Err("GDI+ не запустился".into());
    }
    // Два потока могли дойти сюда одновременно — останется таблица первого; вторая такая же
    // (адреса функций в одной и той же библиотеке), её просто отбрасываем.
    Ok(TABLE.get_or_init(|| table))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Graphics::Gdi::*;

    /// Холст в памяти w×h (без окна): контекст GDI с 32-битной картинкой и доступ к её точкам.
    struct Canvas {
        dc: HDC,
        bmp: HBITMAP,
        old: HGDIOBJ,
        bits: *mut u32,
        w: i32,
        h: i32,
    }

    impl Canvas {
        fn new(w: i32, h: i32) -> Canvas {
            // SAFETY: обычное создание контекста в памяти; структура BITMAPINFO заполнена целиком
            // (остальные поля — нули), bits получает адрес точек, которыми владеет картинка bmp.
            unsafe {
                let dc = CreateCompatibleDC(std::ptr::null_mut());
                let mut bi: BITMAPINFO = std::mem::zeroed();
                bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
                bi.bmiHeader.biWidth = w;
                bi.bmiHeader.biHeight = -h;
                bi.bmiHeader.biPlanes = 1;
                bi.bmiHeader.biBitCount = 32;
                let mut bits: *mut c_void = std::ptr::null_mut();
                let bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
                assert!(!bmp.is_null() && !bits.is_null(), "картинка в памяти не создалась");
                let old = SelectObject(dc, bmp as _);
                Canvas {
                    dc,
                    bmp,
                    old,
                    bits: bits as *mut u32,
                    w,
                    h,
                }
            }
        }

        /// Цвет точки без старшего байта (0xRRGGBB).
        fn px(&self, x: i32, y: i32) -> u32 {
            assert!(x >= 0 && y >= 0 && x < self.w && y < self.h);
            // SAFETY: bits указывает на w*h точек картинки, которая жива, пока жив self;
            // координаты проверены строкой выше. GdiFlush дожидается конца рисования GDI.
            unsafe {
                GdiFlush();
                *self.bits.add((y * self.w + x) as usize) & 0x00FF_FFFF
            }
        }
    }

    impl Drop for Canvas {
        fn drop(&mut self) {
            // SAFETY: возвращаем в контекст прежнюю картинку и удаляем свои объекты — каждый один раз.
            unsafe {
                SelectObject(self.dc, self.old);
                DeleteObject(self.bmp as _);
                DeleteDC(self.dc);
            }
        }
    }

    #[test]
    fn table_loads_and_is_shared() {
        let a = get().expect("GDI+ должна загрузиться");
        let b = get().expect("и во второй раз тоже");
        assert!(std::ptr::eq(a, b), "таблица одна на всю программу");
    }

    #[test]
    fn fills_and_strokes_a_path() {
        let gp = get().unwrap();
        let cv = Canvas::new(40, 40);
        // SAFETY: все объекты GDI+ создаются здесь же, проверяются на успех и удаляются по одному разу;
        // холст g привязан к контексту cv.dc, который живёт дольше g.
        unsafe {
            let mut g: G = std::ptr::null_mut();
            assert_eq!((gp.from_hdc)(cv.dc, &mut g), 0);
            assert_eq!((gp.smoothing)(g, 4), 0);
            assert_eq!((gp.interp)(g, 7), 0);
            assert_eq!((gp.pixel_offset)(g, 2), 0);

            // закрашенный круг в левой половине
            let mut path: G = std::ptr::null_mut();
            assert_eq!((gp.path)(0, &mut path), 0);
            assert_eq!((gp.start_figure)(path), 0);
            assert_eq!((gp.ellipse)(path, 2.0, 12.0, 16.0, 16.0), 0);
            let mut brush: G = std::ptr::null_mut();
            assert_eq!((gp.solid)(0xFFFF_0000, &mut brush), 0);
            assert_eq!((gp.fill_path)(g, brush, path), 0);
            assert_eq!((gp.del_brush)(brush), 0);
            assert_eq!((gp.del_path)(path), 0);

            // толстая зелёная линия со скруглёнными концами в правой половине
            let mut line: G = std::ptr::null_mut();
            assert_eq!((gp.path)(0, &mut line), 0);
            assert_eq!((gp.add_line)(line, 25.0, 20.0, 35.0, 20.0), 0);
            assert_eq!((gp.arc)(line, 24.0, 30.0, 6.0, 6.0, 0.0, 90.0), 0);
            assert_eq!((gp.close)(line), 0);
            let mut pen: G = std::ptr::null_mut();
            assert_eq!((gp.pen)(0xFF00_FF00, 6.0, 2, &mut pen), 0);
            assert_eq!((gp.pen_start_cap)(pen, 2), 0);
            assert_eq!((gp.pen_end_cap)(pen, 2), 0);
            assert_eq!((gp.pen_join)(pen, 2), 0);
            assert_eq!((gp.draw_path)(g, pen, line), 0);
            assert_eq!((gp.del_pen)(pen), 0);
            assert_eq!((gp.del_path)(line), 0);
            assert_eq!((gp.del_graphics)(g), 0);
        }
        assert_eq!(cv.px(10, 20), 0xFF0000, "центр круга залит красным");
        assert_eq!(cv.px(30, 20), 0x00FF00, "середина линии — зелёная");
        assert_eq!(cv.px(20, 2), 0x000000, "вне фигур холст не тронут");
    }

    #[test]
    fn clip_limits_drawing_and_reset_removes_it() {
        let gp = get().unwrap();
        let cv = Canvas::new(40, 20);
        // картинка 8×8 одного цвета; проверяем точки подальше от её краёв: без правил для краёв
        // GDI+ при растяжении оставляет крайние полточки исходной картинки прозрачными
        let src = [0xFF12_3456u32; 64];
        // SAFETY: буфер src живёт дольше картинки bmp, построенной поверх него; остальные объекты
        // создаются и удаляются здесь же по одному разу.
        unsafe {
            let mut g: G = std::ptr::null_mut();
            assert_eq!((gp.from_hdc)(cv.dc, &mut g), 0);
            let mut bmp: G = std::ptr::null_mut();
            assert_eq!((gp.bitmap)(8, 8, 32, 0x0002_2009, src.as_ptr() as *mut u8, &mut bmp), 0);
            let (mut iw, mut ih) = (0u32, 0u32);
            assert_eq!((gp.image_width)(bmp, &mut iw), 0);
            assert_eq!((gp.image_height)(bmp, &mut ih), 0);
            assert_eq!((iw, ih), (8, 8));

            // рисуем на весь холст, но разрешаем только левый квадрат 20×20
            let mut clip: G = std::ptr::null_mut();
            assert_eq!((gp.path)(0, &mut clip), 0);
            assert_eq!((gp.add_line)(clip, 0.0, 0.0, 20.0, 0.0), 0);
            assert_eq!((gp.add_line)(clip, 20.0, 0.0, 20.0, 20.0), 0);
            assert_eq!((gp.add_line)(clip, 20.0, 20.0, 0.0, 20.0), 0);
            assert_eq!((gp.close)(clip), 0);
            assert_eq!((gp.clip_path)(g, clip, 0), 0);
            assert_eq!((gp.interp)(g, 5), 0);
            assert_eq!((gp.draw_image)(g, bmp, 0.0, 0.0, 40.0, 20.0), 0);
            // точки читаем только после удаления холста — тогда всё нарисованное уже в картинке
            assert_eq!((gp.del_graphics)(g), 0);
            assert_eq!(cv.px(10, 10), 0x123456, "внутри ограничения картинка нарисована");
            assert_eq!(cv.px(28, 10), 0x000000, "за ограничением — нет");

            // новый холст: ограничение поставили и сняли — рисуется везде
            let mut g: G = std::ptr::null_mut();
            assert_eq!((gp.from_hdc)(cv.dc, &mut g), 0);
            assert_eq!((gp.clip_path)(g, clip, 0), 0);
            assert_eq!((gp.reset_clip)(g), 0);
            assert_eq!((gp.interp)(g, 5), 0);
            assert_eq!((gp.draw_image)(g, bmp, 0.0, 0.0, 40.0, 20.0), 0);
            assert_eq!((gp.del_graphics)(g), 0);
            assert_eq!(cv.px(28, 10), 0x123456, "после сброса ограничения рисуется везде");

            assert_eq!((gp.del_path)(clip), 0);
            assert_eq!((gp.del_image)(bmp), 0);
        }
    }

    #[test]
    fn draws_a_part_of_an_image_with_edge_rules() {
        let gp = get().unwrap();
        let cv = Canvas::new(8, 8);
        // картинка 2×1: слева красная точка, справа синяя
        let src = [0xFFFF_0000u32, 0xFF00_00FF];
        // SAFETY: буфер src живёт дольше картинки; объекты создаются и удаляются здесь же.
        unsafe {
            let mut g: G = std::ptr::null_mut();
            assert_eq!((gp.from_hdc)(cv.dc, &mut g), 0);
            let mut bmp: G = std::ptr::null_mut();
            assert_eq!((gp.bitmap)(2, 1, 8, 0x0002_2009, src.as_ptr() as *mut u8, &mut bmp), 0);
            let mut attr: G = std::ptr::null_mut();
            assert_eq!((gp.attr_new)(&mut attr), 0);
            assert_eq!((gp.attr_wrap)(attr, 3, 0, 0), 0);
            assert_eq!((gp.interp)(g, 5), 0);
            assert_eq!((gp.pixel_offset)(g, 2), 0);
            // только правая (синяя) точка — на весь холст
            let st = (gp.draw_image_part)(g, bmp, 0, 0, 8, 8, 1, 0, 1, 1, 2, attr, std::ptr::null_mut(), std::ptr::null_mut());
            assert_eq!(st, 0);
            assert_eq!((gp.del_attr)(attr), 0);
            assert_eq!((gp.del_image)(bmp), 0);
            assert_eq!((gp.del_graphics)(g), 0);
        }
        assert_eq!(cv.px(1, 1), 0x0000FF);
        assert_eq!(cv.px(6, 6), 0x0000FF);
    }

    #[test]
    fn missing_file_is_an_error_not_a_crash() {
        let gp = get().unwrap();
        let name = crate::util::wide("Z:\\нет-такой-папки\\нет-такого-файла.png");
        let mut img: G = std::ptr::null_mut();
        // SAFETY: name — строка UTF-16 с нулём на конце, img — место под результат.
        let status = unsafe { (gp.image_from_file)(name.as_ptr(), &mut img) };
        assert_ne!(status, 0);
        assert!(img.is_null());
    }
}
