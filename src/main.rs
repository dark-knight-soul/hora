// Hora — лёгкая программа для Windows: меняет обои по таймеру и показывает большие часы
// прямо на рабочем столе. Живёт в трее, в простое почти не потребляет память и процессор.
//
// Где что лежит (остальные файлы — отдельные части программы: часы, обои, погода, окно настроек и т. д.):
//   cli.rs      — командная строка и служебные режимы (установка, обновление, проверки);
//   winproc/    — главное окно: запуск, цикл сообщений, обработчики сообщений и таймеров;
//   app/        — состояние программы (App) и действия с ним, по темам;
//   menu/       — меню в трее: номера пунктов, сборка, выполнение команд;
//   msg.rs      — номера сообщений и таймеров главного окна;
//   pending.rs  — «ячейка ожидания» для результатов фоновых потоков.
// В самом этом файле — только список модулей и main(). Общих имён в корне нет: каждое берётся
// из своего модуля (crate::app::with_app, crate::menu::Command, crate::msg::T_CLOCK), чтобы было видно, откуда оно.
#![windows_subsystem = "windows"]

mod app;
mod autostart;
mod bg;
mod cli;
mod clock;
mod config;
mod crash;
mod files;
mod gdip;
mod http;
mod i18n;
mod json;
mod live;
mod menu;
mod msg;
mod pending;
mod setup;
mod ui;
mod update;
mod util;
mod wallpaper;
mod weather;
mod winproc;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    cli::run(&args);
}
