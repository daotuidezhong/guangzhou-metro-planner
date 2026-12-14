//! 中文字体与主题样式。
//!
//! egui 自带字体不含汉字。这里在启动时按顺序查找系统中文字体
//! （Windows：微软雅黑/黑体/宋体；macOS：苹方；Linux：思源/文泉驿），
//! 并把它放在字体回退链的最前面；同时启用 eframe 的 system_fonts 作为兜底。
//! 也可以把任意 .ttf/.ttc/.otf 放进程序目录下的 fonts 文件夹来指定字体。

use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId, TextStyle, Theme};
use std::path::PathBuf;
use std::sync::Arc;

/// 候选字体文件（路径, TTC 中的序号）
fn candidates() -> Vec<(PathBuf, u32)> {
    let mut v: Vec<(PathBuf, u32)> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if let Ok(rd) = std::fs::read_dir(dir.join("fonts")) {
                for f in rd.flatten() {
                    let p = f.path();
                    let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("").to_ascii_lowercase();
                    if matches!(ext.as_str(), "ttf" | "otf" | "ttc") {
                        v.push((p, 0));
                    }
                }
            }
        }
    }
    let win = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_string());
    for (f, i) in [("msyh.ttc", 0), ("msyh.ttf", 0), ("Deng.ttf", 0), ("simhei.ttf", 0), ("simsun.ttc", 0)] {
        v.push((PathBuf::from(&win).join("Fonts").join(f), i));
    }
    for (f, i) in [
        ("/System/Library/Fonts/PingFang.ttc", 0),
        ("/System/Library/Fonts/STHeiti Medium.ttc", 0),
        ("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc", 2),
        ("/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc", 2),
        ("/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc", 2),
        ("/usr/share/fonts/truetype/wqy/wqy-microhei.ttc", 0),
        ("/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc", 0),
    ] {
        v.push((PathBuf::from(f), i));
    }
    v
}

/// 安装中文字体，返回所用字体文件（找不到时返回 None，由 system_fonts 兜底）
pub fn install(ctx: &egui::Context) -> Option<String> {
    let mut defs = FontDefinitions::default();
    let mut used = None;
    for (path, index) in candidates() {
        if let Ok(bytes) = std::fs::read(&path) {
            let data = FontData::from_blob(Arc::new(bytes), index);
            defs.font_data.insert("cjk".to_owned(), Arc::new(data));
            for fam in [FontFamily::Proportional, FontFamily::Monospace] {
                defs.families.entry(fam).or_default().insert(0, "cjk".to_owned());
            }
            used = Some(path.display().to_string());
            break;
        }
    }
    ctx.set_fonts(defs);
    used
}

/// 主题强调色
pub const ACCENT: Color32 = Color32::from_rgb(14, 116, 144);

/// 设置字号与配色（亮/暗两套）
pub fn style(ctx: &egui::Context) {
    for theme in [Theme::Light, Theme::Dark] {
        ctx.style_mut_of(theme, |s| {
            s.text_styles = [
                (TextStyle::Heading, FontId::proportional(20.0)),
                (TextStyle::Body, FontId::proportional(14.5)),
                (TextStyle::Button, FontId::proportional(14.0)),
                (TextStyle::Small, FontId::proportional(11.5)),
                (TextStyle::Monospace, FontId::monospace(13.5)),
            ]
            .into();
            s.spacing.item_spacing = egui::vec2(8.0, 6.0);
            s.spacing.button_padding = egui::vec2(10.0, 4.0);
            s.spacing.interact_size.y = 26.0;
            let v = &mut s.visuals;
            v.selection.bg_fill = if theme == Theme::Light {
                Color32::from_rgb(207, 236, 243)
            } else {
                Color32::from_rgb(22, 78, 99)
            };
            v.selection.stroke.color = ACCENT;
            v.hyperlink_color = ACCENT;
            if theme == Theme::Light {
                v.panel_fill = Color32::from_rgb(252, 252, 253);
                v.window_fill = Color32::WHITE;
                v.faint_bg_color = Color32::from_rgb(243, 245, 248);
            }
        });
    }
}

/// 程序图标：白色圆角方块上三条斜向色带（1/2/3 号线配色）
pub fn icon() -> egui::IconData {
    let n = 64usize;
    let mut rgba = vec![0u8; n * n * 4];
    let cols = [[243u8, 208, 62], [0, 98, 155], [236, 161, 84]];
    for y in 0..n {
        for x in 0..n {
            let (fx, fy) = (x as f32, y as f32);
            let corner = 12.0f32;
            let inside = {
                let dx = (corner - fx).max(fx - (n as f32 - 1.0 - corner)).max(0.0);
                let dy = (corner - fy).max(fy - (n as f32 - 1.0 - corner)).max(0.0);
                dx * dx + dy * dy <= corner * corner
            };
            if !inside {
                continue;
            }
            let mut c = [255u8, 255, 255];
            let d = fx + fy;
            for (k, col) in cols.iter().enumerate() {
                let center = 40.0 + k as f32 * 24.0;
                if (d - center).abs() < 8.0 {
                    c = *col;
                }
            }
            let i = (y * n + x) * 4;
            rgba[i..i + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    egui::IconData { rgba, width: n as u32, height: n as u32 }
}
