// 引入集合与格式化所需标准库类型
use std::collections::HashSet;
// 引入 Rune 的物理键码枚举作为跨平台物理按键标识
use rune::PhysicalKeyCode;

// 键盘修饰键枚举：对应 Ctrl、Alt/Option、Shift 与 Command/Meta
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum KeyModifier {
    // Control 修饰键
    Ctrl,
    // Alt / Option 修饰键
    Alt,
    // Shift 修饰键
    Shift,
    // macOS Command / Meta 修饰键
    Meta,
}

// 单个快捷键绑定：由物理键码、展示键帽标签和修饰键集合组成
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyBinding {
    // 物理键码，与键盘布局和 Shift 输出字符解耦
    pub code: PhysicalKeyCode,
    // 用于键帽展示的单键短文本（例如 "←"、"G"、"/"、"F12"）
    pub key_label: &'static str,
    // 按固定顺序排列的修饰键列表
    pub modifiers: Vec<KeyModifier>,
}

// 快捷键分组：用于右侧面板分栏展示
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CommandGroup {
    // 通用控制类（如取消选区/多光标）
    GeneralControl,
    // 剪贴板复制与剪切类
    Clipboard,
    // 光标与词级导航类
    CursorAndWordNav,
    // 行编辑与格式化类
    LineEditing,
    // 多光标与匹配扩展类
    MultiCursor,
    // AST 扩缩、括号跳转与大纲类
    AstAndBrackets,
    // 查找与替换浮层触发类
    FindAndReplace,
}

impl CommandGroup {
    // 返回分组在界面上显示的中文标题
    pub fn label(self, supports_ast: bool) -> &'static str {
        // 根据语言是否支持 AST 动态调整分组标题
        match self {
            // 通用控制组标题
            Self::GeneralControl => "通用控制",
            // 剪贴板组标题
            Self::Clipboard => "剪贴板",
            // 光标与词导航组标题
            Self::CursorAndWordNav => "光标与词导航",
            // 行编辑组标题
            Self::LineEditing => "行编辑",
            // 多光标组标题
            Self::MultiCursor => "多光标",
            // 纯文本模式无 AST 能力时退化展示为“选区与括号”
            Self::AstAndBrackets => {
                if supports_ast {
                    "AST 与括号"
                } else {
                    "选区与括号"
                }
            }
            // 查找与替换组标题
            Self::FindAndReplace => "查找与替换",
        }
    }
}

// 语言语义能力枚举：用于按语言裁剪可用命令与快捷键拦截
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LanguageFeature {
    // 行注释能力（Cmd+/）
    Comment,
    // 结构大纲能力（Cmd+F12、Ctrl+Up/Down）
    Outline,
    // AST 作用域解析能力
    Ast,
    // 代码格式化能力（Alt+Cmd+L）
    Format,
}

// 35 条 IDEA 风格编辑器命令的唯一枚举标识
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CommandId {
    // 取消选区/多光标，或关闭当前激活浮层
    CollapseToSingleCursor,
    // Smart Home：在首个非空白字符与行首第 0 列之间切换
    MoveToLineStart,
    // 跳到当前行尾
    MoveToLineEnd,
    // 跳到文件开头
    MoveToFileStart,
    // 跳到文件末尾
    MoveToFileEnd,
    // 向左跳过一个词
    MoveWordLeft,
    // 向右跳过一个词
    MoveWordRight,
    // 打开跳转到指定行输入条
    GotoLine,
    // 复制：无选区时复制光标所在整行
    Copy,
    // 剪切：无选区时剪切光标所在整行
    Cut,
    // 删除当前光标所在行
    DeleteLine,
    // 复制当前行到下方
    DuplicateLine,
    // 折行但光标保留在折断前位置
    SplitLine,
    // 合并当前行与下一行
    JoinLines,
    // 在下方插入新行并保留缩进
    InsertLineBelow,
    // 在上方插入新行并保留缩进
    InsertLineAbove,
    // 向上移动当前行或选中多行
    MoveLineUp,
    // 向下移动当前行或选中多行
    MoveLineDown,
    // 切换行注释
    ToggleLineComment,
    // 格式化文档代码
    FormatCode,
    // 向下可逆扩展/收缩列光标
    CloneCaretBelow,
    // 向上可逆扩展/收缩列光标
    CloneCaretAbove,
    // 选中下一个匹配词项
    SelectNextOccurrence,
    // 回退上一个匹配词项
    UnselectOccurrence,
    // 选中全文所有匹配词项
    SelectAllOccurrences,
    // 基于 AST（或纯文本层级）扩大选区
    ExpandSelection,
    // 回退选区历史栈缩小选区
    ShrinkSelection,
    // 跳到外层左括号（跳过非代码区间）
    JumpToEnclosingOpenBracket,
    // 从括号跳转历史栈内收回到上一位置
    JumpToInnerBracket,
    // 跳到匹配的另一侧括号
    JumpToMatchingBracket,
    // 切换文件大纲弹窗
    ShowOutline,
    // 跳到上一个大纲符号
    PrevOutlineItem,
    // 跳到下一个大纲符号
    NextOutlineItem,
    // 打开查找条
    OpenFind,
    // 打开替换条
    OpenReplace,
}

// 每条命令的静态元信息描述
#[derive(Clone, Debug)]
pub struct CommandSpec {
    // 命令枚举标识
    pub id: CommandId,
    // 所属右侧边栏分组
    pub group: CommandGroup,
    // 默认中文命令名称
    pub title: &'static str,
    // 无 AST 时（如纯文本）的替代中文名称
    pub plain_title: Option<&'static str>,
    // macOS 默认快捷键绑定
    pub default_binding: KeyBinding,
    // 是否支持叠加“跳转时同时选中”修饰键
    pub supports_shift_selection: bool,
    // 是否要求编辑器本体聚焦才触发
    pub requires_editor_focus: bool,
    // 该命令依赖的语言能力（None 表示全语言通用）
    pub required_feature: Option<LanguageFeature>,
}

// 闭开 UTF-8 字节区间（start <= end）
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextRange {
    // 起始字节偏移
    pub start: usize,
    // 结束字节偏移（不含）
    pub end: usize,
}

impl TextRange {
    // 构造一个闭开文本字节区间
    pub const fn new(start: usize, end: usize) -> Self {
        // 返回起止字节范围实例
        Self { start, end }
    }

    // 返回区间字节长度
    pub const fn len(self) -> usize {
        // 使用饱和减法避免下溢
        self.end.saturating_sub(self.start)
    }

    // 判断区间是否为空
    pub const fn is_empty(self) -> bool {
        // 当起点大于等于终点时为空
        self.start >= self.end
    }

    // 判断指定字节位置是否落在区间内
    pub const fn contains(self, offset: usize) -> bool {
        // 闭开区间判断 [start, end)
        offset >= self.start && offset < self.end
    }
}

// 带方向的光标或选区（anchor 为锚点，active 为活动端）
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SelectionRange {
    // 选区固定锚点字节偏移
    pub anchor: usize,
    // 选区活动光标字节偏移
    pub active: usize,
}

impl SelectionRange {
    // 构造折叠光标（anchor 与 active 相等）
    pub const fn collapsed(offset: usize) -> Self {
        // 返回无选区的单点光标
        Self {
            anchor: offset,
            active: offset,
        }
    }

    // 返回归一化后的有序字节范围（start <= end）
    pub const fn ordered(self) -> TextRange {
        // 取较小值为起点，较大值为终点
        if self.anchor <= self.active {
            TextRange::new(self.anchor, self.active)
        } else {
            TextRange::new(self.active, self.anchor)
        }
    }

    // 判断该选区是否折叠为单点光标
    pub const fn is_collapsed(self) -> bool {
        // 锚点等于活动端即为空选区
        self.anchor == self.active
    }
}

// 文本编辑纯函数返回值：更新后的全文与多光标选区列表
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEditResult {
    // 编辑完成后的完整文档文本
    pub text: String,
    // 同步调整后的光标/选区集合
    pub selections: Vec<SelectionRange>,
}

// 可逆列光标记忆锚点：记录起始行、当前头行与目标字符列
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColumnCaretAnchor {
    // 最初按列扩展时的起始行号（0-based）
    pub anchor_line: usize,
    // 当前延伸到的前沿行号（0-based）
    pub head_line: usize,
    // 记忆的逻辑字符列号，跨短行不丢失
    pub target_column: usize,
}

// 大纲符号类型枚举
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutlineItemKind {
    // 接口或 Trait
    Interface,
    // 类定义
    Class,
    // 结构体或枚举
    Struct,
    // 顶层函数
    Function,
    // 类/结构体方法
    Method,
    // 字段或属性
    Property,
    // 常量或变量
    Variable,
    // Markdown 标题
    Heading,
}

impl OutlineItemKind {
    // 返回用于大纲列表徽章的单字符缩写
    pub const fn badge(self) -> &'static str {
        // 按类型返回对应的短徽章字母
        match self {
            Self::Interface => "I",
            Self::Class => "C",
            Self::Struct => "S",
            Self::Function => "F",
            Self::Method => "M",
            Self::Property => "P",
            Self::Variable => "V",
            Self::Heading => "H",
        }
    }
}

// 大纲条目结构
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutlineItem {
    // 符号展示名称
    pub name: String,
    // 符号分类
    pub kind: OutlineItemKind,
    // 缩进层级（0 为顶层）
    pub depth: usize,
    // 符号在文档中的 UTF-8 字节偏移
    pub offset: usize,
    // 符号所在行号（1-based）
    pub line: usize,
}

// 当前激活的浮层上下文（决定 Escape 优先关闭浮层还是折叠选区）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActiveOverlay {
    // 无浮层激活
    None,
    // 查找栏开启
    Find,
    // 替换栏开启
    Replace,
    // 跳转到行输入条开启
    GotoLine,
    // 大纲弹窗开启
    Outline,
}

// 支持的示例语言枚举
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LanguageId {
    // TypeScript 语言
    TypeScript,
    // Rust 语言
    Rust,
    // Python 语言
    Python,
    // Go 语言
    Go,
    // Markdown 文档
    Markdown,
    // 纯文本（关闭注释、大纲、AST 与格式化）
    PlainText,
}

impl LanguageId {
    // 所有可选语言列表（按界面下拉展示顺序排列）
    pub const ALL: &'static [LanguageId] = &[
        Self::TypeScript,
        Self::Rust,
        Self::Python,
        Self::Go,
        Self::Markdown,
        Self::PlainText,
    ];

    // 返回界面下拉菜单显示的语言名称
    pub const fn label(self) -> &'static str {
        // 映射语言枚举到人类可读名称
        match self {
            Self::TypeScript => "TypeScript",
            Self::Rust => "Rust",
            Self::Python => "Python",
            Self::Go => "Go",
            Self::Markdown => "Markdown",
            Self::PlainText => "Plain Text",
        }
    }

    // 返回在大纲标题栏展示的模拟文件名
    pub const fn file_name(self) -> &'static str {
        // 映射语言枚举到对应示例文件名
        match self {
            Self::TypeScript => "TaskFormatter.ts",
            Self::Rust => "task_formatter.rs",
            Self::Python => "task_formatter.py",
            Self::Go => "task_formatter.go",
            Self::Markdown => "OVERVIEW.md",
            Self::PlainText => "notes.txt",
        }
    }

    // 返回传给 rune-kit CodeEditor 的语言标识符（纯文本返回 None）
    pub const fn syntax_lang(self) -> Option<&'static str> {
        // 映射语言枚举到 rune-highlights 识别的语言名
        match self {
            Self::TypeScript => Some("typescript"),
            Self::Rust => Some("rust"),
            Self::Python => Some("python"),
            Self::Go => Some("go"),
            Self::Markdown => Some("markdown"),
            Self::PlainText => None,
        }
    }

    // 返回该语言的行注释前缀（纯文本与 Markdown 无单行代码注释）
    pub const fn comment_prefix(self) -> Option<&'static str> {
        // 映射语言枚举到单行注释标记
        match self {
            Self::TypeScript | Self::Rust | Self::Go => Some("//"),
            Self::Python => Some("#"),
            Self::Markdown | Self::PlainText => None,
        }
    }

    // 返回当前语言启用的语义能力集合
    pub fn capabilities(self) -> HashSet<LanguageFeature> {
        // 创建能力哈希集合
        let mut caps = HashSet::new();
        // 根据语言逐项开启对应能力
        match self {
            Self::TypeScript | Self::Rust | Self::Python | Self::Go => {
                // 代码语言开启注释、大纲、AST 与格式化全部四项能力
                caps.insert(LanguageFeature::Comment);
                caps.insert(LanguageFeature::Outline);
                caps.insert(LanguageFeature::Ast);
                caps.insert(LanguageFeature::Format);
            }
            Self::Markdown => {
                // Markdown 开启大纲、AST 章节结构与格式化（不启用代码注释前缀）
                caps.insert(LanguageFeature::Outline);
                caps.insert(LanguageFeature::Ast);
                caps.insert(LanguageFeature::Format);
            }
            Self::PlainText => {
                // 纯文本刻意保持空能力集合，以验证能力驱动快捷键裁剪
            }
        }
        // 返回裁剪后的能力集合
        caps
    }
}
