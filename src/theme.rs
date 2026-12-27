use crate::macos;
use crate::model::{FileKind, SymKind};
use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId, TextStyle};
use std::sync::Arc;

/// 시스템 글꼴을 매핑해서 쓴다. 앱에 글꼴을 넣지 않으므로 한글 글꼴도 용량과 메모리를 차지하지 않는다.
pub fn install_fonts(ctx: &egui::Context) {
    let mut d = FontDefinitions::empty();
    let list = [
        ("mono", "/System/Library/Fonts/SFNSMono.ttf"),
        ("menlo", "/System/Library/Fonts/Menlo.ttc"),
        ("sans", "/System/Library/Fonts/SFNS.ttf"),
        ("korean", "/System/Library/Fonts/AppleSDGothicNeo.ttc"),
        ("wide", "/System/Library/Fonts/Supplemental/Arial Unicode.ttf"),
    ];
    let mut have = vec![];
    for (name, path) in list {
        if let Some(b) = macos::map_font(path) {
            d.font_data.insert(name.into(), Arc::new(FontData::from_static(b)));
            have.push(name);
        }
    }
    let pick = |order: &[&str]| -> Vec<String> {
        order.iter().filter(|n| have.contains(n)).map(|n| n.to_string()).collect()
    };
    d.families.insert(FontFamily::Monospace, pick(&["mono", "menlo", "korean", "wide"]));
    d.families.insert(FontFamily::Proportional, pick(&["sans", "korean", "wide", "menlo"]));
    ctx.set_fonts(d);
    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Heading, FontId::proportional(16.0)),
            (TextStyle::Body, FontId::proportional(13.0)),
            (TextStyle::Button, FontId::proportional(13.0)),
            (TextStyle::Small, FontId::proportional(11.0)),
            (TextStyle::Monospace, FontId::monospace(11.5)),
        ]
        .into();
        s.spacing.item_spacing = egui::vec2(6.0, 5.0);
        s.spacing.button_padding = egui::vec2(8.0, 3.0);
        s.interaction.tooltip_delay = 0.4;
    });
}

pub struct Palette {
    pub bg: Color32,
    pub dir: Color32,
    pub dir_line: Color32,
    pub dir_text: Color32,
    pub node: Color32,
    pub node_line: Color32,
    pub text: Color32,
    pub weak: Color32,
    pub edge: Color32,
    pub inner: Color32,
    pub cycle: Color32,
    pub outgoing: Color32,
    pub incoming: Color32,
    pub select: Color32,
    /// 고른 것과 서로 쓰고 쓰이는 것
    pub both: Color32,
    /// 기준점 이후에 바뀐 것
    pub fresh: Color32,
}

const fn c(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

pub const DARK: Palette = Palette {
    bg: c(24, 25, 28),
    dir: c(31, 33, 37),
    dir_line: c(58, 61, 68),
    dir_text: c(152, 158, 168),
    node: c(41, 43, 49),
    node_line: c(72, 76, 85),
    text: c(222, 225, 230),
    weak: c(140, 146, 156),
    edge: c(118, 128, 145),
    inner: c(150, 138, 98),
    cycle: c(236, 92, 88),
    outgoing: c(240, 138, 56),
    incoming: c(92, 170, 245),
    select: c(255, 222, 89),
    both: c(190, 134, 240),
    fresh: c(96, 206, 120),
};

pub const LIGHT: Palette = Palette {
    bg: c(244, 245, 247),
    dir: c(236, 238, 241),
    dir_line: c(203, 207, 214),
    dir_text: c(92, 99, 110),
    node: c(255, 255, 255),
    node_line: c(190, 195, 203),
    text: c(33, 36, 41),
    weak: c(108, 115, 126),
    edge: c(120, 130, 146),
    inner: c(160, 140, 80),
    cycle: c(207, 52, 48),
    outgoing: c(200, 92, 10),
    incoming: c(24, 110, 200),
    select: c(250, 204, 21),
    both: c(130, 70, 200),
    fresh: c(28, 142, 62),
};

pub fn kind_color(k: FileKind) -> Color32 {
    match k {
        FileKind::C => c(74, 122, 190),
        FileKind::Cpp => c(98, 98, 196),
        FileKind::Rust => c(188, 98, 52),
        FileKind::Python => c(56, 136, 108),
        FileKind::Ts => c(40, 112, 176),
        FileKind::Js => c(146, 122, 30),
        FileKind::Java => c(176, 72, 66),
        FileKind::Kotlin => c(140, 84, 196),
        FileKind::Image => c(170, 76, 132),
        FileKind::Media => c(134, 82, 168),
        FileKind::Data => c(110, 116, 78),
        FileKind::Doc => c(92, 104, 120),
        FileKind::Other => c(98, 98, 102),
    }
}

pub fn sym_color(k: SymKind, dark: bool) -> Color32 {
    let v = match k {
        SymKind::Class | SymKind::Enum | SymKind::Trait | SymKind::Alias => (c(120, 200, 180), c(0, 120, 100)),
        SymKind::Function | SymKind::Method => (c(130, 176, 240), c(28, 92, 180)),
        SymKind::Field | SymKind::Variable => (c(214, 178, 120), c(146, 96, 10)),
        SymKind::Macro => (c(208, 140, 190), c(150, 50, 120)),
    };
    if dark { v.0 } else { v.1 }
}

pub fn alpha(c: Color32, a: f32) -> Color32 {
    c.gamma_multiply(a)
}

/// 코드 화면의 글자색
pub fn code_color(k: crate::syntax::Class, dark: bool) -> Color32 {
    use crate::syntax::Class::*;
    let v = match k {
        Plain => (c(214, 218, 224), c(36, 40, 46)),
        Keyword => (c(198, 146, 233), c(136, 48, 160)),
        Text => (c(152, 200, 126), c(40, 116, 50)),
        Comment => (c(124, 131, 143), c(116, 124, 134)),
        Number => (c(220, 160, 110), c(168, 84, 10)),
        Call => (c(118, 178, 240), c(20, 92, 180)),
        Type => (c(110, 200, 190), c(0, 116, 108)),
    };
    if dark { v.0 } else { v.1 }
}
