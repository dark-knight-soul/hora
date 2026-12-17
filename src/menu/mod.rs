// Меню значка в трее и команды программы. Те же команды использует окно настроек (ui.rs).
//   ids.rs     — команды (Command) и их номера для Windows;
//   labels.rs  — списки вариантов с подписями (общие для меню и окна настроек);
//   build.rs   — сборка и показ меню;
//   actions.rs — что делает каждая команда.
mod actions;
mod build;
mod ids;
mod labels;

pub(crate) use actions::{on_menu, After};
pub(crate) use build::{show_menu, MenuPick};
pub(crate) use ids::{Command, SchedPick, MON_MENU_MAX, VPICK_MAX};
pub(crate) use labels::{ANIMS, ANIM_SPEEDS, BACKDROPS, CLOCK_MONS, COLORS, FAV_MIXES, FONTS, FONTS2, INTERVALS, LANGS, LIVE_DENSITY};
pub(crate) use labels::{
    LIVE_EFFECTS, LIVE_MODES, OPACITIES, POSITIONS, SCALES, SOURCES, STYLES, UI_LANGS, UI_THEMES, VIDEO_SOURCES, WALL_MODES,
};
