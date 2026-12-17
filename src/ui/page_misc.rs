// Раздел «Прочее»: автозапуск, горячие клавиши, тема и язык окна, файлы программы, обновления, выход.
use super::draw::Ctx;
use super::icons::Ic;
use super::pages::{scale, Page};
use super::paint::memory_text;
use super::theme::{t_error, t_main, t_sec};
use super::F;
use crate::i18n::tr;
use crate::menu::{Command, UI_LANGS, UI_THEMES};
use windows_sys::Win32::Graphics::Gdi::{DT_END_ELLIPSIS, DT_LEFT, DT_SINGLELINE, DT_VCENTER};

/// Рисует раздел; возвращает полную высоту содержимого (для прокрутки).
pub(super) fn draw(c: &mut Ctx, pg: &mut Page, mut y: f32) -> f32 {
    let (x, w, sn) = (pg.x, pg.w, pg.sn);
    let p = scale(pg.s);
    y = c.toggle(
        x,
        y,
        w,
        tr("Запускать вместе с Windows"),
        tr("Hora будет стартовать сама при входе в систему"),
        sn.autostart,
        Command::Autostart.id(),
    );
    // горячие клавиши: сочетания из config.ini; занятое другой программой — помечаем
    let busy = |ok: bool| if !ok && sn.cfg.hotkeys { tr(" (занято)") } else { "" };
    let hk = if crate::i18n::en() {
        format!(
            "{}{} — next · {}{} — favorites · {}{} — hide · {}{} — this window",
            sn.cfg.hotkey_next,
            busy(sn.hotkeys_ok[0]),
            sn.cfg.hotkey_fav,
            busy(sn.hotkeys_ok[1]),
            sn.cfg.hotkey_ban,
            busy(sn.hotkeys_ok[3]),
            sn.cfg.hotkey_open,
            busy(sn.hotkeys_ok[2])
        )
    } else {
        format!(
            "{}{} — следующие · {}{} — в избранное · {}{} — не показывать · {}{} — это окно",
            sn.cfg.hotkey_next,
            busy(sn.hotkeys_ok[0]),
            sn.cfg.hotkey_fav,
            busy(sn.hotkeys_ok[1]),
            sn.cfg.hotkey_ban,
            busy(sn.hotkeys_ok[3]),
            sn.cfg.hotkey_open,
            busy(sn.hotkeys_ok[2])
        )
    };
    y = c.toggle(x, y, w, tr("Горячие клавиши"), &hk, sn.cfg.hotkeys, Command::Hotkeys.id());
    let items: Vec<_> = UI_THEMES
        .iter()
        .enumerate()
        .map(|(i, (v, t))| (tr(t).to_string(), Command::UiTheme(i).id(), sn.cfg.ui_theme == *v))
        .collect();
    y = c.group(
        x,
        y,
        w,
        tr("Тема окна"),
        tr("«Как в Windows» — следует за светлым или тёмным режимом системы"),
        &items,
    );
    let langs: Vec<_> = UI_LANGS
        .iter()
        .enumerate()
        .map(|(i, (v, t))| (tr(t).to_string(), Command::UiLang(i).id(), sn.cfg.ui_lang == *v))
        .collect();
    y = c.group(
        x,
        y,
        w,
        "Язык интерфейса · Language",
        tr("Язык окна и меню (часы — в разделе «Часы»)"),
        &langs,
    );
    y = files_card(c, pg, y);
    y = about_card(c, pg, y);
    y = c.toggle(
        x,
        y,
        w,
        tr("Проверять обновления автоматически"),
        tr("Раз в день спрашивать GitHub, нет ли новой версии"),
        sn.cfg.update_check,
        Command::UpdateAuto.id(),
    );
    c.btn(x, y + p(4.0), tr("Выйти из Hora"), Command::Exit.id(), 2, Some(Ic::Power));
    y += p(46.0);
    y + pg.scroll + p(20.0)
}

/// Карточка «Файлы»: настройки, журнал, папка программы, сообщение о проблеме; возвращает y под ней.
fn files_card(c: &mut Ctx, pg: &Page, mut y: f32) -> f32 {
    let (x, w) = (pg.x, pg.w);
    let p = scale(pg.s);
    y = c.card(x, y, w, |c, x, y, w| {
        let y = c.head(x, y, w, tr("Файлы"), "");
        // не поместились в ширину (узкое окно, крупный текст) — переносятся на следующую строку
        let y = c.btn_row(
            x,
            y,
            w,
            &[
                (tr("Все настройки"), Command::Config.id(), 0, Some(Ic::File)),
                (tr("Журнал"), Command::OpenLog.id(), 0, Some(Ic::List)),
                (tr("Папка программы"), Command::OpenDir.id(), 0, Some(Ic::Folder)),
            ],
        );
        // форма «Ошибка» на GitHub с уже вписанными версией и Windows (и отчётом о падении, если было)
        c.btn(x, y + p(8.0), tr("Сообщить о проблеме"), Command::Report.id(), 0, Some(Ic::Next));
        y + p(46.0)
    });
    y
}

/// Карточка «О программе»: версия, память, источники и обновления; возвращает y под ней.
fn about_card(c: &mut Ctx, pg: &Page, mut y: f32) -> f32 {
    let (x, w, sn) = (pg.x, pg.w, pg.sn);
    let p = scale(pg.s);
    let mem = memory_text(c.mem);
    y = c.card(x, y, w, |c, x, y, w| {
        c.text(
            x,
            y,
            w,
            p(22.0),
            &format!("Hora {}", env!("CARGO_PKG_VERSION")),
            F::H2,
            t_main(),
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        c.text(
            x,
            y + p(26.0),
            w,
            p(20.0),
            &(if crate::i18n::en() {
                format!("Memory now: {mem} MB (with this window open; less after closing it)")
            } else {
                format!("Память сейчас: {mem} МБ (с открытым окном; после закрытия — меньше)")
            }),
            F::Small,
            t_sec(),
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        // цифра меняется сама — окно по таймеру перерисует только эту строку
        if !c.dry {
            c.mem_line = Some(c.rect(x, y + p(26.0), w, p(20.0)));
        }
        c.text(
            x,
            y + p(48.0),
            w,
            p(20.0),
            tr("Обои: wallhaven.cc · Погода: open-meteo.com · Шрифты: Google Fonts (OFL)"),
            F::Small,
            t_sec(),
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
        // обновления: состояние и кнопки
        let upd = &sn.update;
        let mut y = y + p(80.0);
        let col = if upd.failed { t_error() } else { t_main() };
        // длинное сообщение об ошибке не обрезаем, а переносим (до трёх строк)
        y += c.message(x, y, w, p(22.0), p(66.0), &upd.text, F::Body, col) + p(8.0);
        if let Some(v) = &upd.available {
            let label = if crate::i18n::en() {
                format!("Update to {v}")
            } else {
                format!("Обновить до {v}")
            };
            y = c.btn_row(
                x,
                y,
                w,
                &[
                    (&label, Command::UpdateNow.id(), 1, Some(Ic::Next)),
                    (tr("Что нового"), Command::UpdatePage.id(), 0, Some(Ic::File)),
                ],
            );
        } else if !upd.busy {
            c.btn(x, y, tr("Проверить обновления"), Command::UpdateCheck.id(), 0, Some(Ic::Refresh));
            y += p(38.0);
        }
        y
    });
    y
}
