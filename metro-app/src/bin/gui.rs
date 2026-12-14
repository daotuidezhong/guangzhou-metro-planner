//! 图形界面版入口（Windows 下不弹出控制台窗口）
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    if let Err(e) = metro_app::gui::run() {
        eprintln!("图形界面启动失败：{e}");
        std::process::exit(1);
    }
}
