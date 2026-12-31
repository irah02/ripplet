//! Line icons for apps: [`icon`] draws one, sized like text and coloured
//! like it.
//!
//! The set is a subset of [Lucide](https://lucide.dev) (ISC licence, see
//! `assets/icons/LICENSE`), drawn at a 1.75 stroke. They're embedded in the
//! binary and served to GPUI under `ripplet/icons/`.
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! # fn undo() {}
//! # fn main() {
//! div().flex().gap_2().child(icon(Icon::Brush)).child("Brush");
//! ui::icon_button("undo", Icon::Undo2, "Undo", false).on_click(move |_, _, _| undo());
//! # }
//! ```

use std::borrow::Cow;

use gpui::{AssetSource, Div, IntoElement, ParentElement, SharedString, Styled, canvas, div, px};

/// An icon from Ripplet's built-in set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Icon {
    /// Lucide's `arrow-down` icon.
    ArrowDown,
    /// Lucide's `arrow-left` icon.
    ArrowLeft,
    /// Lucide's `arrow-right` icon.
    ArrowRight,
    /// Lucide's `arrow-up` icon.
    ArrowUp,
    /// Lucide's `bell` icon.
    Bell,
    /// Lucide's `bold` icon.
    Bold,
    /// Lucide's `book` icon.
    Book,
    /// Lucide's `bookmark` icon.
    Bookmark,
    /// Lucide's `brush` icon.
    Brush,
    /// Lucide's `calendar` icon.
    Calendar,
    /// Lucide's `check` icon.
    Check,
    /// Lucide's `chevron-down` icon.
    ChevronDown,
    /// Lucide's `chevron-left` icon.
    ChevronLeft,
    /// Lucide's `chevron-right` icon.
    ChevronRight,
    /// Lucide's `chevron-up` icon.
    ChevronUp,
    /// Lucide's `circle` icon.
    Circle,
    /// Lucide's `clipboard` icon.
    Clipboard,
    /// Lucide's `clock` icon.
    Clock,
    /// Lucide's `copy` icon.
    Copy,
    /// Lucide's `crop` icon.
    Crop,
    /// Lucide's `cross` icon.
    Cross,
    /// Lucide's `crosshair` icon.
    Crosshair,
    /// Lucide's `download` icon.
    Download,
    /// Lucide's `droplet` icon.
    Droplet,
    /// Lucide's `ellipsis` icon.
    Ellipsis,
    /// Lucide's `ellipsis-vertical` icon.
    EllipsisVertical,
    /// Lucide's `eraser` icon.
    Eraser,
    /// Lucide's `external-link` icon.
    ExternalLink,
    /// Lucide's `eye` icon.
    Eye,
    /// Lucide's `eye-off` icon.
    EyeOff,
    /// Lucide's `file` icon.
    File,
    /// Lucide's `file-image` icon.
    FileImage,
    /// Lucide's `file-plus` icon.
    FilePlus,
    /// Lucide's `file-text` icon.
    FileText,
    /// Lucide's `filter` icon.
    Filter,
    /// Lucide's `flip-horizontal` icon.
    FlipHorizontal,
    /// Lucide's `flip-vertical` icon.
    FlipVertical,
    /// Lucide's `folder` icon.
    Folder,
    /// Lucide's `folder-open` icon.
    FolderOpen,
    /// Lucide's `folder-plus` icon.
    FolderPlus,
    /// Lucide's `frame` icon.
    Frame,
    /// Lucide's `grid-2x2` icon.
    Grid2x2,
    /// Lucide's `grip-vertical` icon.
    GripVertical,
    /// Lucide's `hand` icon.
    Hand,
    /// Lucide's `heart` icon.
    Heart,
    /// Lucide's `history` icon.
    History,
    /// Lucide's `house` icon.
    House,
    /// Lucide's `image` icon.
    Image,
    /// Lucide's `images` icon.
    Images,
    /// Lucide's `info` icon.
    Info,
    /// Lucide's `italic` icon.
    Italic,
    /// Lucide's `keyboard` icon.
    Keyboard,
    /// Lucide's `lasso` icon.
    Lasso,
    /// Lucide's `layers` icon.
    Layers,
    /// Lucide's `layout-panel-left` icon.
    LayoutPanelLeft,
    /// Lucide's `link` icon.
    Link,
    /// Lucide's `lock` icon.
    Lock,
    /// Lucide's `lock-open` icon.
    LockOpen,
    /// Lucide's `log-out` icon.
    LogOut,
    /// Lucide's `mail` icon.
    Mail,
    /// Lucide's `maximize` icon.
    Maximize,
    /// Lucide's `menu` icon.
    Menu,
    /// Lucide's `message-square` icon.
    MessageSquare,
    /// Lucide's `minimize` icon.
    Minimize,
    /// Lucide's `minus` icon.
    Minus,
    /// Lucide's `monitor` icon.
    Monitor,
    /// Lucide's `moon` icon.
    Moon,
    /// Lucide's `move` icon.
    Move,
    /// Lucide's `mouse-pointer-2` icon.
    MousePointer2,
    /// Lucide's `paint-bucket` icon.
    PaintBucket,
    /// Lucide's `paintbrush` icon.
    Paintbrush,
    /// Lucide's `palette` icon.
    Palette,
    /// Lucide's `pause` icon.
    Pause,
    /// Lucide's `pen` icon.
    Pen,
    /// Lucide's `pencil` icon.
    Pencil,
    /// Lucide's `pipette` icon.
    Pipette,
    /// Lucide's `play` icon.
    Play,
    /// Lucide's `volume-2` icon.
    Volume2,
    /// Lucide's `skip-back` icon.
    SkipBack,
    /// Lucide's `skip-forward` icon.
    SkipForward,
    /// Lucide's `plus` icon.
    Plus,
    /// Lucide's `redo-2` icon.
    Redo2,
    /// Lucide's `refresh-cw` icon.
    RefreshCw,
    /// Lucide's `rotate-ccw` icon.
    RotateCcw,
    /// Lucide's `rotate-cw` icon.
    RotateCw,
    /// Lucide's `ruler` icon.
    Ruler,
    /// Lucide's `save` icon.
    Save,
    /// Lucide's `scan` icon.
    Scan,
    /// Lucide's `search` icon.
    Search,
    /// Lucide's `settings` icon.
    Settings,
    /// Lucide's `settings-2` icon.
    Settings2,
    /// Lucide's `share` icon.
    Share,
    /// Lucide's `shapes` icon.
    Shapes,
    /// Lucide's `sliders-horizontal` icon.
    SlidersHorizontal,
    /// Lucide's `sliders-vertical` icon.
    SlidersVertical,
    /// Lucide's `sparkles` icon.
    Sparkles,
    /// Lucide's `square` icon.
    Square,
    /// Lucide's `square-dashed` icon.
    SquareDashed,
    /// Lucide's `star` icon.
    Star,
    /// Lucide's `sun` icon.
    Sun,
    /// Lucide's `sun-moon` icon.
    SunMoon,
    /// Lucide's `swatch-book` icon.
    SwatchBook,
    /// Lucide's `trash-2` icon.
    Trash2,
    /// Lucide's `triangle-alert` icon.
    TriangleAlert,
    /// Lucide's `type` icon.
    Type,
    /// Lucide's `underline` icon.
    Underline,
    /// Lucide's `undo-2` icon.
    Undo2,
    /// Lucide's `upload` icon.
    Upload,
    /// Lucide's `user` icon.
    User,
    /// Lucide's `wand-sparkles` icon.
    WandSparkles,
    /// Lucide's `x` icon.
    X,
    /// Lucide's `zoom-in` icon.
    ZoomIn,
    /// Lucide's `zoom-out` icon.
    ZoomOut,
    /// Lucide's `blend` icon.
    Blend,
    /// Lucide's `contrast` icon.
    Contrast,
    /// Lucide's `spline` icon.
    Spline,
    /// Lucide's `circle-dashed` icon.
    CircleDashed,
    /// Lucide's `scissors` icon.
    Scissors,
    /// Lucide's `stamp` icon.
    Stamp,
    /// Lucide's `arrow-left-right` icon.
    ArrowLeftRight,
    /// Lucide's `chart-column` icon.
    ChartColumn,
    /// Lucide's `compass` icon.
    Compass,
    /// Lucide's `panel-right` icon.
    PanelRight,
    /// Lucide's `list-filter` icon.
    ListFilter,
    /// Lucide's `printer` icon.
    Printer,
    /// Lucide's `shield-check` icon.
    ShieldCheck,
    /// Lucide's `signature` icon.
    Signature,
    /// Lucide's `highlighter` icon.
    Highlighter,
    /// Lucide's `file-down` icon.
    FileDown,
    /// Lucide's `merge` icon.
    Merge,
    /// Lucide's `split` icon.
    Split,
    /// Lucide's `pen-tool` icon.
    PenTool,
    /// Lucide's `file-lock` icon.
    FileLock,
    /// Lucide's `files` icon.
    Files,
    /// Lucide's `book-open` icon.
    BookOpen,
    /// Lucide's `gauge` icon.
    Gauge,
    /// Lucide's `file-output` icon.
    FileOutput,
    /// Lucide's `strikethrough` icon.
    Strikethrough,
    /// Lucide's `line-squiggle` icon.
    LineSquiggle,
    /// Lucide's `slash` icon.
    Slash,
    /// Lucide's `move-up-right` icon.
    MoveUpRight,
    /// Lucide's `pentagon` icon.
    Pentagon,
    /// Lucide's `cloud` icon.
    Cloud,
    /// Lucide's `text-cursor-input` icon.
    TextCursorInput,
    /// Lucide's `message-square-quote` icon.
    MessageSquareQuote,
    /// Lucide's `sticky-note` icon.
    StickyNote,
    /// Lucide's `paperclip` icon.
    Paperclip,
    /// Lucide's `pen-line` icon.
    PenLine,
    /// Lucide's `circle-dot` icon.
    CircleDot,
}

impl Icon {
    /// Every icon, for pickers and galleries.
    pub const ALL: &[Icon] = &[
        Icon::ArrowDown,
        Icon::ArrowLeft,
        Icon::ArrowRight,
        Icon::ArrowUp,
        Icon::Bell,
        Icon::Bold,
        Icon::Book,
        Icon::Bookmark,
        Icon::Brush,
        Icon::Calendar,
        Icon::Check,
        Icon::ChevronDown,
        Icon::ChevronLeft,
        Icon::ChevronRight,
        Icon::ChevronUp,
        Icon::Circle,
        Icon::Clipboard,
        Icon::Clock,
        Icon::Copy,
        Icon::Crop,
        Icon::Cross,
        Icon::Crosshair,
        Icon::Download,
        Icon::Droplet,
        Icon::Ellipsis,
        Icon::EllipsisVertical,
        Icon::Eraser,
        Icon::ExternalLink,
        Icon::Eye,
        Icon::EyeOff,
        Icon::File,
        Icon::FileImage,
        Icon::FilePlus,
        Icon::FileText,
        Icon::Filter,
        Icon::FlipHorizontal,
        Icon::FlipVertical,
        Icon::Folder,
        Icon::FolderOpen,
        Icon::FolderPlus,
        Icon::Frame,
        Icon::Grid2x2,
        Icon::GripVertical,
        Icon::Hand,
        Icon::Heart,
        Icon::History,
        Icon::House,
        Icon::Image,
        Icon::Images,
        Icon::Info,
        Icon::Italic,
        Icon::Keyboard,
        Icon::Lasso,
        Icon::Layers,
        Icon::LayoutPanelLeft,
        Icon::Link,
        Icon::Lock,
        Icon::LockOpen,
        Icon::LogOut,
        Icon::Mail,
        Icon::Maximize,
        Icon::Menu,
        Icon::MessageSquare,
        Icon::Minimize,
        Icon::Minus,
        Icon::Monitor,
        Icon::Moon,
        Icon::Move,
        Icon::MousePointer2,
        Icon::PaintBucket,
        Icon::Paintbrush,
        Icon::Palette,
        Icon::Pause,
        Icon::Pen,
        Icon::Pencil,
        Icon::Pipette,
        Icon::Play,
        Icon::Volume2,
        Icon::SkipBack,
        Icon::SkipForward,
        Icon::Plus,
        Icon::Redo2,
        Icon::RefreshCw,
        Icon::RotateCcw,
        Icon::RotateCw,
        Icon::Ruler,
        Icon::Save,
        Icon::Scan,
        Icon::Search,
        Icon::Settings,
        Icon::Settings2,
        Icon::Share,
        Icon::Shapes,
        Icon::SlidersHorizontal,
        Icon::SlidersVertical,
        Icon::Sparkles,
        Icon::Square,
        Icon::SquareDashed,
        Icon::Star,
        Icon::Sun,
        Icon::SunMoon,
        Icon::SwatchBook,
        Icon::Trash2,
        Icon::TriangleAlert,
        Icon::Type,
        Icon::Underline,
        Icon::Undo2,
        Icon::Upload,
        Icon::User,
        Icon::WandSparkles,
        Icon::X,
        Icon::ZoomIn,
        Icon::ZoomOut,
        Icon::Blend,
        Icon::Contrast,
        Icon::Spline,
        Icon::CircleDashed,
        Icon::Scissors,
        Icon::Stamp,
        Icon::ArrowLeftRight,
        Icon::ChartColumn,
        Icon::Compass,
        Icon::PanelRight,
        Icon::ListFilter,
        Icon::Printer,
        Icon::ShieldCheck,
        Icon::Signature,
        Icon::Highlighter,
        Icon::FileDown,
        Icon::Merge,
        Icon::Split,
        Icon::PenTool,
        Icon::FileLock,
        Icon::Files,
        Icon::BookOpen,
        Icon::Gauge,
        Icon::FileOutput,
        Icon::Strikethrough,
        Icon::LineSquiggle,
        Icon::Slash,
        Icon::MoveUpRight,
        Icon::Pentagon,
        Icon::Cloud,
        Icon::TextCursorInput,
        Icon::MessageSquareQuote,
        Icon::StickyNote,
        Icon::Paperclip,
        Icon::PenLine,
        Icon::CircleDot,
    ];

    /// The icon's Lucide name, such as `"paint-bucket"`.
    pub fn name(self) -> &'static str {
        match self {
            Icon::ArrowDown => "arrow-down",
            Icon::ArrowLeft => "arrow-left",
            Icon::ArrowRight => "arrow-right",
            Icon::ArrowUp => "arrow-up",
            Icon::Bell => "bell",
            Icon::Bold => "bold",
            Icon::Book => "book",
            Icon::Bookmark => "bookmark",
            Icon::Brush => "brush",
            Icon::Calendar => "calendar",
            Icon::Check => "check",
            Icon::ChevronDown => "chevron-down",
            Icon::ChevronLeft => "chevron-left",
            Icon::ChevronRight => "chevron-right",
            Icon::ChevronUp => "chevron-up",
            Icon::Circle => "circle",
            Icon::Clipboard => "clipboard",
            Icon::Clock => "clock",
            Icon::Copy => "copy",
            Icon::Crop => "crop",
            Icon::Cross => "cross",
            Icon::Crosshair => "crosshair",
            Icon::Download => "download",
            Icon::Droplet => "droplet",
            Icon::Ellipsis => "ellipsis",
            Icon::EllipsisVertical => "ellipsis-vertical",
            Icon::Eraser => "eraser",
            Icon::ExternalLink => "external-link",
            Icon::Eye => "eye",
            Icon::EyeOff => "eye-off",
            Icon::File => "file",
            Icon::FileImage => "file-image",
            Icon::FilePlus => "file-plus",
            Icon::FileText => "file-text",
            Icon::Filter => "filter",
            Icon::FlipHorizontal => "flip-horizontal",
            Icon::FlipVertical => "flip-vertical",
            Icon::Folder => "folder",
            Icon::FolderOpen => "folder-open",
            Icon::FolderPlus => "folder-plus",
            Icon::Frame => "frame",
            Icon::Grid2x2 => "grid-2x2",
            Icon::GripVertical => "grip-vertical",
            Icon::Hand => "hand",
            Icon::Heart => "heart",
            Icon::History => "history",
            Icon::House => "house",
            Icon::Image => "image",
            Icon::Images => "images",
            Icon::Info => "info",
            Icon::Italic => "italic",
            Icon::Keyboard => "keyboard",
            Icon::Lasso => "lasso",
            Icon::Layers => "layers",
            Icon::LayoutPanelLeft => "layout-panel-left",
            Icon::Link => "link",
            Icon::Lock => "lock",
            Icon::LockOpen => "lock-open",
            Icon::LogOut => "log-out",
            Icon::Mail => "mail",
            Icon::Maximize => "maximize",
            Icon::Menu => "menu",
            Icon::MessageSquare => "message-square",
            Icon::Minimize => "minimize",
            Icon::Minus => "minus",
            Icon::Monitor => "monitor",
            Icon::Moon => "moon",
            Icon::Move => "move",
            Icon::MousePointer2 => "mouse-pointer-2",
            Icon::PaintBucket => "paint-bucket",
            Icon::Paintbrush => "paintbrush",
            Icon::Palette => "palette",
            Icon::Pause => "pause",
            Icon::Pen => "pen",
            Icon::Pencil => "pencil",
            Icon::Pipette => "pipette",
            Icon::Play => "play",
            Icon::Volume2 => "volume-2",
            Icon::SkipBack => "skip-back",
            Icon::SkipForward => "skip-forward",
            Icon::Plus => "plus",
            Icon::Redo2 => "redo-2",
            Icon::RefreshCw => "refresh-cw",
            Icon::RotateCcw => "rotate-ccw",
            Icon::RotateCw => "rotate-cw",
            Icon::Ruler => "ruler",
            Icon::Save => "save",
            Icon::Scan => "scan",
            Icon::Search => "search",
            Icon::Settings => "settings",
            Icon::Settings2 => "settings-2",
            Icon::Share => "share",
            Icon::Shapes => "shapes",
            Icon::SlidersHorizontal => "sliders-horizontal",
            Icon::SlidersVertical => "sliders-vertical",
            Icon::Sparkles => "sparkles",
            Icon::Square => "square",
            Icon::SquareDashed => "square-dashed",
            Icon::Star => "star",
            Icon::Sun => "sun",
            Icon::SunMoon => "sun-moon",
            Icon::SwatchBook => "swatch-book",
            Icon::Trash2 => "trash-2",
            Icon::TriangleAlert => "triangle-alert",
            Icon::Type => "type",
            Icon::Underline => "underline",
            Icon::Undo2 => "undo-2",
            Icon::Upload => "upload",
            Icon::User => "user",
            Icon::WandSparkles => "wand-sparkles",
            Icon::X => "x",
            Icon::ZoomIn => "zoom-in",
            Icon::ZoomOut => "zoom-out",
            Icon::Blend => "blend",
            Icon::Contrast => "contrast",
            Icon::Spline => "spline",
            Icon::CircleDashed => "circle-dashed",
            Icon::Scissors => "scissors",
            Icon::Stamp => "stamp",
            Icon::ArrowLeftRight => "arrow-left-right",
            Icon::ChartColumn => "chart-column",
            Icon::Compass => "compass",
            Icon::PanelRight => "panel-right",
            Icon::ListFilter => "list-filter",
            Icon::Printer => "printer",
            Icon::ShieldCheck => "shield-check",
            Icon::Signature => "signature",
            Icon::Highlighter => "highlighter",
            Icon::FileDown => "file-down",
            Icon::Merge => "merge",
            Icon::Split => "split",
            Icon::PenTool => "pen-tool",
            Icon::FileLock => "file-lock",
            Icon::Files => "files",
            Icon::BookOpen => "book-open",
            Icon::Gauge => "gauge",
            Icon::FileOutput => "file-output",
            Icon::Strikethrough => "strikethrough",
            Icon::LineSquiggle => "line-squiggle",
            Icon::Slash => "slash",
            Icon::MoveUpRight => "move-up-right",
            Icon::Pentagon => "pentagon",
            Icon::Cloud => "cloud",
            Icon::TextCursorInput => "text-cursor-input",
            Icon::MessageSquareQuote => "message-square-quote",
            Icon::StickyNote => "sticky-note",
            Icon::Paperclip => "paperclip",
            Icon::PenLine => "pen-line",
            Icon::CircleDot => "circle-dot",
        }
    }

    /// The asset path GPUI loads it from.
    pub fn path(self) -> SharedString {
        SharedString::from(format!("{PREFIX}{}.svg", self.name()))
    }
}

/// A 16px icon in the current text colour: like CSS `currentColor`, it
/// takes the colour of the text around it (so a button's hover colour
/// recolours its icon too). Size it with `.size(..)`; colour it with
/// `.text_color(..)` on it or on any parent.
pub fn icon(icon: Icon) -> Div {
    let path = icon.path();
    div().size(px(16.)).flex_none().child(
        canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| {
                // Read at paint time, when the parents' text styles apply.
                let color = window.text_style().color;
                window
                    .paint_svg(bounds, path.clone(), None, gpui::TransformationMatrix::unit(), color, cx)
                    .ok();
            },
        )
        .size_full(),
    )
}

impl IntoElement for Icon {
    type Element = Div;

    fn into_element(self) -> Div {
        icon(self)
    }
}

pub(crate) const PREFIX: &str = "ripplet/icons/";

fn file(name: &str) -> Option<&'static [u8]> {
    Some(match name {
        "arrow-down" => include_bytes!("../assets/icons/arrow-down.svg"),
        "arrow-left" => include_bytes!("../assets/icons/arrow-left.svg"),
        "arrow-right" => include_bytes!("../assets/icons/arrow-right.svg"),
        "arrow-up" => include_bytes!("../assets/icons/arrow-up.svg"),
        "bell" => include_bytes!("../assets/icons/bell.svg"),
        "bold" => include_bytes!("../assets/icons/bold.svg"),
        "book" => include_bytes!("../assets/icons/book.svg"),
        "bookmark" => include_bytes!("../assets/icons/bookmark.svg"),
        "brush" => include_bytes!("../assets/icons/brush.svg"),
        "calendar" => include_bytes!("../assets/icons/calendar.svg"),
        "check" => include_bytes!("../assets/icons/check.svg"),
        "chevron-down" => include_bytes!("../assets/icons/chevron-down.svg"),
        "chevron-left" => include_bytes!("../assets/icons/chevron-left.svg"),
        "chevron-right" => include_bytes!("../assets/icons/chevron-right.svg"),
        "chevron-up" => include_bytes!("../assets/icons/chevron-up.svg"),
        "circle" => include_bytes!("../assets/icons/circle.svg"),
        "clipboard" => include_bytes!("../assets/icons/clipboard.svg"),
        "clock" => include_bytes!("../assets/icons/clock.svg"),
        "copy" => include_bytes!("../assets/icons/copy.svg"),
        "crop" => include_bytes!("../assets/icons/crop.svg"),
        "cross" => include_bytes!("../assets/icons/cross.svg"),
        "crosshair" => include_bytes!("../assets/icons/crosshair.svg"),
        "download" => include_bytes!("../assets/icons/download.svg"),
        "droplet" => include_bytes!("../assets/icons/droplet.svg"),
        "ellipsis" => include_bytes!("../assets/icons/ellipsis.svg"),
        "ellipsis-vertical" => include_bytes!("../assets/icons/ellipsis-vertical.svg"),
        "eraser" => include_bytes!("../assets/icons/eraser.svg"),
        "external-link" => include_bytes!("../assets/icons/external-link.svg"),
        "eye" => include_bytes!("../assets/icons/eye.svg"),
        "eye-off" => include_bytes!("../assets/icons/eye-off.svg"),
        "file" => include_bytes!("../assets/icons/file.svg"),
        "file-image" => include_bytes!("../assets/icons/file-image.svg"),
        "file-plus" => include_bytes!("../assets/icons/file-plus.svg"),
        "file-text" => include_bytes!("../assets/icons/file-text.svg"),
        "filter" => include_bytes!("../assets/icons/filter.svg"),
        "flip-horizontal" => include_bytes!("../assets/icons/flip-horizontal.svg"),
        "flip-vertical" => include_bytes!("../assets/icons/flip-vertical.svg"),
        "folder" => include_bytes!("../assets/icons/folder.svg"),
        "folder-open" => include_bytes!("../assets/icons/folder-open.svg"),
        "folder-plus" => include_bytes!("../assets/icons/folder-plus.svg"),
        "frame" => include_bytes!("../assets/icons/frame.svg"),
        "grid-2x2" => include_bytes!("../assets/icons/grid-2x2.svg"),
        "grip-vertical" => include_bytes!("../assets/icons/grip-vertical.svg"),
        "hand" => include_bytes!("../assets/icons/hand.svg"),
        "heart" => include_bytes!("../assets/icons/heart.svg"),
        "history" => include_bytes!("../assets/icons/history.svg"),
        "house" => include_bytes!("../assets/icons/house.svg"),
        "image" => include_bytes!("../assets/icons/image.svg"),
        "images" => include_bytes!("../assets/icons/images.svg"),
        "info" => include_bytes!("../assets/icons/info.svg"),
        "italic" => include_bytes!("../assets/icons/italic.svg"),
        "keyboard" => include_bytes!("../assets/icons/keyboard.svg"),
        "lasso" => include_bytes!("../assets/icons/lasso.svg"),
        "layers" => include_bytes!("../assets/icons/layers.svg"),
        "layout-panel-left" => include_bytes!("../assets/icons/layout-panel-left.svg"),
        "link" => include_bytes!("../assets/icons/link.svg"),
        "lock" => include_bytes!("../assets/icons/lock.svg"),
        "lock-open" => include_bytes!("../assets/icons/lock-open.svg"),
        "log-out" => include_bytes!("../assets/icons/log-out.svg"),
        "mail" => include_bytes!("../assets/icons/mail.svg"),
        "maximize" => include_bytes!("../assets/icons/maximize.svg"),
        "menu" => include_bytes!("../assets/icons/menu.svg"),
        "message-square" => include_bytes!("../assets/icons/message-square.svg"),
        "minimize" => include_bytes!("../assets/icons/minimize.svg"),
        "minus" => include_bytes!("../assets/icons/minus.svg"),
        "monitor" => include_bytes!("../assets/icons/monitor.svg"),
        "moon" => include_bytes!("../assets/icons/moon.svg"),
        "move" => include_bytes!("../assets/icons/move.svg"),
        "mouse-pointer-2" => include_bytes!("../assets/icons/mouse-pointer-2.svg"),
        "paint-bucket" => include_bytes!("../assets/icons/paint-bucket.svg"),
        "paintbrush" => include_bytes!("../assets/icons/paintbrush.svg"),
        "palette" => include_bytes!("../assets/icons/palette.svg"),
        "pause" => include_bytes!("../assets/icons/pause.svg"),
        "pen" => include_bytes!("../assets/icons/pen.svg"),
        "pencil" => include_bytes!("../assets/icons/pencil.svg"),
        "pipette" => include_bytes!("../assets/icons/pipette.svg"),
        "play" => include_bytes!("../assets/icons/play.svg"),
        "volume-2" => include_bytes!("../assets/icons/volume-2.svg"),
        "skip-back" => include_bytes!("../assets/icons/skip-back.svg"),
        "skip-forward" => include_bytes!("../assets/icons/skip-forward.svg"),
        "plus" => include_bytes!("../assets/icons/plus.svg"),
        "redo-2" => include_bytes!("../assets/icons/redo-2.svg"),
        "refresh-cw" => include_bytes!("../assets/icons/refresh-cw.svg"),
        "rotate-ccw" => include_bytes!("../assets/icons/rotate-ccw.svg"),
        "rotate-cw" => include_bytes!("../assets/icons/rotate-cw.svg"),
        "ruler" => include_bytes!("../assets/icons/ruler.svg"),
        "save" => include_bytes!("../assets/icons/save.svg"),
        "scan" => include_bytes!("../assets/icons/scan.svg"),
        "search" => include_bytes!("../assets/icons/search.svg"),
        "settings" => include_bytes!("../assets/icons/settings.svg"),
        "settings-2" => include_bytes!("../assets/icons/settings-2.svg"),
        "share" => include_bytes!("../assets/icons/share.svg"),
        "shapes" => include_bytes!("../assets/icons/shapes.svg"),
        "sliders-horizontal" => include_bytes!("../assets/icons/sliders-horizontal.svg"),
        "sliders-vertical" => include_bytes!("../assets/icons/sliders-vertical.svg"),
        "sparkles" => include_bytes!("../assets/icons/sparkles.svg"),
        "square" => include_bytes!("../assets/icons/square.svg"),
        "square-dashed" => include_bytes!("../assets/icons/square-dashed.svg"),
        "star" => include_bytes!("../assets/icons/star.svg"),
        "sun" => include_bytes!("../assets/icons/sun.svg"),
        "sun-moon" => include_bytes!("../assets/icons/sun-moon.svg"),
        "swatch-book" => include_bytes!("../assets/icons/swatch-book.svg"),
        "trash-2" => include_bytes!("../assets/icons/trash-2.svg"),
        "triangle-alert" => include_bytes!("../assets/icons/triangle-alert.svg"),
        "type" => include_bytes!("../assets/icons/type.svg"),
        "underline" => include_bytes!("../assets/icons/underline.svg"),
        "undo-2" => include_bytes!("../assets/icons/undo-2.svg"),
        "upload" => include_bytes!("../assets/icons/upload.svg"),
        "user" => include_bytes!("../assets/icons/user.svg"),
        "wand-sparkles" => include_bytes!("../assets/icons/wand-sparkles.svg"),
        "x" => include_bytes!("../assets/icons/x.svg"),
        "zoom-in" => include_bytes!("../assets/icons/zoom-in.svg"),
        "zoom-out" => include_bytes!("../assets/icons/zoom-out.svg"),
        "blend" => include_bytes!("../assets/icons/blend.svg"),
        "contrast" => include_bytes!("../assets/icons/contrast.svg"),
        "spline" => include_bytes!("../assets/icons/spline.svg"),
        "circle-dashed" => include_bytes!("../assets/icons/circle-dashed.svg"),
        "scissors" => include_bytes!("../assets/icons/scissors.svg"),
        "stamp" => include_bytes!("../assets/icons/stamp.svg"),
        "arrow-left-right" => include_bytes!("../assets/icons/arrow-left-right.svg"),
        "chart-column" => include_bytes!("../assets/icons/chart-column.svg"),
        "compass" => include_bytes!("../assets/icons/compass.svg"),
        "panel-right" => include_bytes!("../assets/icons/panel-right.svg"),
        "list-filter" => include_bytes!("../assets/icons/list-filter.svg"),
        "printer" => include_bytes!("../assets/icons/printer.svg"),
        "shield-check" => include_bytes!("../assets/icons/shield-check.svg"),
        "signature" => include_bytes!("../assets/icons/signature.svg"),
        "highlighter" => include_bytes!("../assets/icons/highlighter.svg"),
        "file-down" => include_bytes!("../assets/icons/file-down.svg"),
        "merge" => include_bytes!("../assets/icons/merge.svg"),
        "split" => include_bytes!("../assets/icons/split.svg"),
        "pen-tool" => include_bytes!("../assets/icons/pen-tool.svg"),
        "file-lock" => include_bytes!("../assets/icons/file-lock.svg"),
        "files" => include_bytes!("../assets/icons/files.svg"),
        "book-open" => include_bytes!("../assets/icons/book-open.svg"),
        "gauge" => include_bytes!("../assets/icons/gauge.svg"),
        "file-output" => include_bytes!("../assets/icons/file-output.svg"),
        "strikethrough" => include_bytes!("../assets/icons/strikethrough.svg"),
        "line-squiggle" => include_bytes!("../assets/icons/line-squiggle.svg"),
        "slash" => include_bytes!("../assets/icons/slash.svg"),
        "move-up-right" => include_bytes!("../assets/icons/move-up-right.svg"),
        "pentagon" => include_bytes!("../assets/icons/pentagon.svg"),
        "cloud" => include_bytes!("../assets/icons/cloud.svg"),
        "text-cursor-input" => include_bytes!("../assets/icons/text-cursor-input.svg"),
        "message-square-quote" => include_bytes!("../assets/icons/message-square-quote.svg"),
        "sticky-note" => include_bytes!("../assets/icons/sticky-note.svg"),
        "paperclip" => include_bytes!("../assets/icons/paperclip.svg"),
        "pen-line" => include_bytes!("../assets/icons/pen-line.svg"),
        "circle-dot" => include_bytes!("../assets/icons/circle-dot.svg"),
        _ => return None,
    })
}

/// Serves Ripplet's assets (the icons), then falls back to the app's own
/// asset source, if it set one with [`RippletApp::assets`](crate::RippletApp::assets).
/// Ripplet's icons, then each further source in order (the app's own
/// assets first). A source that fails or has nothing for a path passes it
/// on; the last failure is reported if none had it.
pub(crate) struct Assets(pub Vec<Box<dyn AssetSource>>);

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        if let Some(name) = path.strip_prefix(PREFIX).and_then(|p| p.strip_suffix(".svg")) {
            return Ok(file(name).map(Cow::Borrowed));
        }
        let mut failure = None;
        for source in &self.0 {
            match source.load(path) {
                Ok(Some(bytes)) => return Ok(Some(bytes)),
                Ok(None) => {}
                Err(e) => failure = Some(e),
            }
        }
        failure.map_or(Ok(None), Err)
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        let mut out = Vec::new();
        if PREFIX.starts_with(path) || path.starts_with(PREFIX) {
            out.extend(Icon::ALL.iter().map(|i| i.path()));
        }
        for source in &self.0 {
            if let Ok(found) = source.list(path) {
                out.extend(found);
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_is_embedded_and_served() {
        let assets = Assets(Vec::new());
        for icon in Icon::ALL {
            let bytes = assets.load(&icon.path()).unwrap().unwrap_or_else(|| panic!("{icon:?} missing"));
            assert!(bytes.starts_with(b"<svg"), "{icon:?}");
        }
        assert!(assets.load("ripplet/icons/nope.svg").unwrap().is_none());
        assert!(assets.load("other/thing.png").unwrap().is_none());
    }
}
