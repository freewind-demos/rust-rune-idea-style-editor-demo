// 引入集合与路径/文件标准库，用于绑定映射及仓库内 keymap.json 持久化
use std::collections::{HashMap, HashSet};
// 引入文件系统与路径类型
use std::fs;
use std::path::{Path, PathBuf};
// 引入 Rune 的平台修饰键位与物理键码类型
use rune::{Mods, PhysicalKeyCode};
// 引入 JSON 解析与构建工具
use serde_json::{json, Map, Value};

// 引入本项目的核心命令与绑定数据类型
use crate::types::{
    CommandGroup, CommandId, CommandSpec, KeyBinding, KeyModifier, LanguageFeature,
};

// 固定分组展示顺序
pub const COMMAND_GROUP_ORDER: &[CommandGroup] = &[
    // 第一组：通用控制
    CommandGroup::GeneralControl,
    // 第二组：剪贴板
    CommandGroup::Clipboard,
    // 第三组：光标与词导航
    CommandGroup::CursorAndWordNav,
    // 第三组：行编辑
    CommandGroup::LineEditing,
    // 第四组：多光标
    CommandGroup::MultiCursor,
    // 第五组：AST 与括号
    CommandGroup::AstAndBrackets,
    // 第六组：查找与替换
    CommandGroup::FindAndReplace,
];

// 辅助构造函数：简化快捷键声明表中的绑定创建
fn kb(code: PhysicalKeyCode, key_label: &'static str, modifiers: &[KeyModifier]) -> KeyBinding {
    // 返回包含归一化修饰键顺序的绑定结构
    KeyBinding {
        code,
        key_label,
        modifiers: sort_modifiers(modifiers),
    }
}

// 将修饰键列表去重并按 ⌃ -> ⌥ -> ⇧ -> ⌘ 的固定顺序排列
pub fn sort_modifiers(modifiers: &[KeyModifier]) -> Vec<KeyModifier> {
    // 用有序去重集合规范修饰键顺序
    let mut unique: Vec<KeyModifier> = Vec::with_capacity(modifiers.len());
    // 依次检查四种标准修饰键并按枚举顺序追加
    for candidate in [
        KeyModifier::Ctrl,
        KeyModifier::Alt,
        KeyModifier::Shift,
        KeyModifier::Meta,
    ] {
        // 若输入中包含该修饰键且尚未收录，则加入结果
        if modifiers.contains(&candidate) && !unique.contains(&candidate) {
            unique.push(candidate);
        }
    }
    // 返回排序去重后的修饰键列表
    unique
}

// 将 Rune 的 Mods 标志转换为规范的 KeyModifier 列表
pub fn mods_to_modifiers(mods: Mods) -> Vec<KeyModifier> {
    // 分配最多四个修饰键的容量
    let mut out = Vec::with_capacity(4);
    // macOS 下 cmd 与 logo 均代表 Command；其他平台 cmd 代表主快捷键修饰符
    let is_meta = if cfg!(target_os = "macos") {
        mods.cmd || mods.logo
    } else {
        mods.logo
    };
    // 在非 macOS 平台上 cmd 会与 ctrl 同时出现，避免重复映射
    let is_ctrl = if cfg!(target_os = "macos") {
        mods.ctrl
    } else {
        mods.ctrl || mods.cmd
    };
    // 按标准顺序依次填入生效修饰键
    if is_ctrl {
        out.push(KeyModifier::Ctrl);
    }
    if mods.alt {
        out.push(KeyModifier::Alt);
    }
    if mods.shift {
        out.push(KeyModifier::Shift);
    }
    if is_meta {
        out.push(KeyModifier::Meta);
    }
    // 返回已排序的修饰键列表
    out
}

// 构建 35 条 IDEA 风格快捷键的单一事实来源声明表
pub fn all_command_specs() -> Vec<CommandSpec> {
    // 返回完整命令规范列表
    vec![
        // 1. 通用控制：Esc 取消选区/多光标或关闭浮层
        CommandSpec {
            id: CommandId::CollapseToSingleCursor,
            group: CommandGroup::GeneralControl,
            title: "取消选区/多光标",
            plain_title: None,
            default_binding: kb(PhysicalKeyCode::Escape, "⎋", &[]),
            supports_shift_selection: false,
            requires_editor_focus: true,
            required_feature: None,
        },
        // 2. 光标与词导航：Cmd+Left Smart Home 行首
        CommandSpec {
            id: CommandId::MoveToLineStart,
            group: CommandGroup::CursorAndWordNav,
            title: "跳到行首",
            plain_title: None,
            default_binding: kb(PhysicalKeyCode::ArrowLeft, "←", &[KeyModifier::Meta]),
            supports_shift_selection: true,
            requires_editor_focus: true,
            required_feature: None,
        },
        // 3. 光标与词导航：Cmd+Right 行尾
        CommandSpec {
            id: CommandId::MoveToLineEnd,
            group: CommandGroup::CursorAndWordNav,
            title: "跳到行尾",
            plain_title: None,
            default_binding: kb(PhysicalKeyCode::ArrowRight, "→", &[KeyModifier::Meta]),
            supports_shift_selection: true,
            requires_editor_focus: true,
            required_feature: None,
        },
        // 4. 光标与词导航：Cmd+Up 文件头
        CommandSpec {
            id: CommandId::MoveToFileStart,
            group: CommandGroup::CursorAndWordNav,
            title: "跳到文件头",
            plain_title: None,
            default_binding: kb(PhysicalKeyCode::ArrowUp, "↑", &[KeyModifier::Meta]),
            supports_shift_selection: true,
            requires_editor_focus: true,
            required_feature: None,
        },
        // 5. 光标与词导航：Cmd+Down 文件尾
        CommandSpec {
            id: CommandId::MoveToFileEnd,
            group: CommandGroup::CursorAndWordNav,
            title: "跳到文件尾",
            plain_title: None,
            default_binding: kb(PhysicalKeyCode::ArrowDown, "↓", &[KeyModifier::Meta]),
            supports_shift_selection: true,
            requires_editor_focus: true,
            required_feature: None,
        },
        // 6. 光标与词导航：Alt+Left 前跳一个词
        CommandSpec {
            id: CommandId::MoveWordLeft,
            group: CommandGroup::CursorAndWordNav,
            title: "前跳一个词",
            plain_title: None,
            default_binding: kb(PhysicalKeyCode::ArrowLeft, "←", &[KeyModifier::Alt]),
            supports_shift_selection: true,
            requires_editor_focus: true,
            required_feature: None,
        },
        // 7. 光标与词导航：Alt+Right 后跳一个词
        CommandSpec {
            id: CommandId::MoveWordRight,
            group: CommandGroup::CursorAndWordNav,
            title: "后跳一个词",
            plain_title: None,
            default_binding: kb(PhysicalKeyCode::ArrowRight, "→", &[KeyModifier::Alt]),
            supports_shift_selection: true,
            requires_editor_focus: true,
            required_feature: None,
        },
        // 8. 光标与词导航：Cmd+G 跳转到指定行
        CommandSpec {
            id: CommandId::GotoLine,
            group: CommandGroup::CursorAndWordNav,
            title: "跳转到指定行",
            plain_title: None,
            default_binding: kb(PhysicalKeyCode::KeyG, "G", &[KeyModifier::Meta]),
            supports_shift_selection: false,
            requires_editor_focus: false,
            required_feature: None,
        },
        // 9. 剪贴板：Cmd+C 复制（无选区时复制整行）
        CommandSpec {
            id: CommandId::Copy,
            group: CommandGroup::Clipboard,
            title: "复制（无选区复制整行）",
            plain_title: None,
            default_binding: kb(PhysicalKeyCode::KeyC, "C", &[KeyModifier::Meta]),
            supports_shift_selection: false,
            requires_editor_focus: true,
            required_feature: None,
        },
        // 10. 剪贴板：Cmd+X 剪切（无选区时剪切整行）
        CommandSpec {
            id: CommandId::Cut,
            group: CommandGroup::Clipboard,
            title: "剪切（无选区剪切整行）",
            plain_title: None,
            default_binding: kb(PhysicalKeyCode::KeyX, "X", &[KeyModifier::Meta]),
            supports_shift_selection: false,
            requires_editor_focus: true,
            required_feature: None,
        },
        // 11. 行编辑：Cmd+Y 删除当前行
        CommandSpec {
            id: CommandId::DeleteLine,
            group: CommandGroup::LineEditing,
            title: "删除当前行",
            plain_title: None,
            default_binding: kb(PhysicalKeyCode::KeyY, "Y", &[KeyModifier::Meta]),
            supports_shift_selection: false,
            requires_editor_focus: true,
            required_feature: None,
        },
        // 10. 行编辑：Cmd+D 复制行到下方
        CommandSpec {
            id: CommandId::DuplicateLine,
            group: CommandGroup::LineEditing,
            title: "复制行到下方",
            plain_title: None,
            default_binding: kb(PhysicalKeyCode::KeyD, "D", &[KeyModifier::Meta]),
            supports_shift_selection: false,
            requires_editor_focus: true,
            required_feature: None,
        },
        // 11. 行编辑：Cmd+Enter 折行但光标保持原位
        CommandSpec {
            id: CommandId::SplitLine,
            group: CommandGroup::LineEditing,
            title: "折成两行但光标不变",
            plain_title: None,
            default_binding: kb(PhysicalKeyCode::Enter, "↩", &[KeyModifier::Meta]),
            supports_shift_selection: false,
            requires_editor_focus: true,
            required_feature: None,
        },
        // 12. 行编辑：Shift+Cmd+J 合并相邻两行
        CommandSpec {
            id: CommandId::JoinLines,
            group: CommandGroup::LineEditing,
            title: "合并相邻两行",
            plain_title: None,
            default_binding: kb(
                PhysicalKeyCode::KeyJ,
                "J",
                &[KeyModifier::Shift, KeyModifier::Meta],
            ),
            supports_shift_selection: false,
            requires_editor_focus: true,
            required_feature: None,
        },
        // 13. 行编辑：Shift+Enter 下方插入新行
        CommandSpec {
            id: CommandId::InsertLineBelow,
            group: CommandGroup::LineEditing,
            title: "下方插入新行",
            plain_title: None,
            default_binding: kb(PhysicalKeyCode::Enter, "↩", &[KeyModifier::Shift]),
            supports_shift_selection: false,
            requires_editor_focus: true,
            required_feature: None,
        },
        // 14. 行编辑：Shift+Cmd+Enter 上方插入新行
        CommandSpec {
            id: CommandId::InsertLineAbove,
            group: CommandGroup::LineEditing,
            title: "上方插入新行",
            plain_title: None,
            default_binding: kb(
                PhysicalKeyCode::Enter,
                "↩",
                &[KeyModifier::Shift, KeyModifier::Meta],
            ),
            supports_shift_selection: false,
            requires_editor_focus: true,
            required_feature: None,
        },
        // 15. 行编辑：Alt+Up 向上移动行
        CommandSpec {
            id: CommandId::MoveLineUp,
            group: CommandGroup::LineEditing,
            title: "向上移动行",
            plain_title: None,
            default_binding: kb(PhysicalKeyCode::ArrowUp, "↑", &[KeyModifier::Alt]),
            supports_shift_selection: false,
            requires_editor_focus: true,
            required_feature: None,
        },
        // 16. 行编辑：Alt+Down 向下移动行
        CommandSpec {
            id: CommandId::MoveLineDown,
            group: CommandGroup::LineEditing,
            title: "向下移动行",
            plain_title: None,
            default_binding: kb(PhysicalKeyCode::ArrowDown, "↓", &[KeyModifier::Alt]),
            supports_shift_selection: false,
            requires_editor_focus: true,
            required_feature: None,
        },
        // 17. 行编辑：Cmd+/ 切换行注释（受 Comment 能力裁剪）
        CommandSpec {
            id: CommandId::ToggleLineComment,
            group: CommandGroup::LineEditing,
            title: "注释/取消注释",
            plain_title: None,
            default_binding: kb(PhysicalKeyCode::Slash, "/", &[KeyModifier::Meta]),
            supports_shift_selection: false,
            requires_editor_focus: true,
            required_feature: Some(LanguageFeature::Comment),
        },
        // 18. 行编辑：Alt+Cmd+L 格式化代码（受 Format 能力裁剪）
        CommandSpec {
            id: CommandId::FormatCode,
            group: CommandGroup::LineEditing,
            title: "格式化代码",
            plain_title: None,
            default_binding: kb(
                PhysicalKeyCode::KeyL,
                "L",
                &[KeyModifier::Alt, KeyModifier::Meta],
            ),
            supports_shift_selection: false,
            requires_editor_focus: true,
            required_feature: Some(LanguageFeature::Format),
        },
        // 19. 多光标：Ctrl+Shift+Down 向下增/收列光标
        CommandSpec {
            id: CommandId::CloneCaretBelow,
            group: CommandGroup::MultiCursor,
            title: "向下增/收列光标",
            plain_title: None,
            default_binding: kb(
                PhysicalKeyCode::ArrowDown,
                "↓",
                &[KeyModifier::Ctrl, KeyModifier::Shift],
            ),
            supports_shift_selection: false,
            requires_editor_focus: true,
            required_feature: None,
        },
        // 20. 多光标：Ctrl+Shift+Up 向上增/收列光标
        CommandSpec {
            id: CommandId::CloneCaretAbove,
            group: CommandGroup::MultiCursor,
            title: "向上增/收列光标",
            plain_title: None,
            default_binding: kb(
                PhysicalKeyCode::ArrowUp,
                "↑",
                &[KeyModifier::Ctrl, KeyModifier::Shift],
            ),
            supports_shift_selection: false,
            requires_editor_focus: true,
            required_feature: None,
        },
        // 21. 多光标：Ctrl+G 选中下一个匹配
        CommandSpec {
            id: CommandId::SelectNextOccurrence,
            group: CommandGroup::MultiCursor,
            title: "选中下一个匹配",
            plain_title: None,
            default_binding: kb(PhysicalKeyCode::KeyG, "G", &[KeyModifier::Ctrl]),
            supports_shift_selection: false,
            requires_editor_focus: true,
            required_feature: None,
        },
        // 22. 多光标：Ctrl+Shift+G 回退上一个匹配
        CommandSpec {
            id: CommandId::UnselectOccurrence,
            group: CommandGroup::MultiCursor,
            title: "回退上一个匹配",
            plain_title: None,
            default_binding: kb(
                PhysicalKeyCode::KeyG,
                "G",
                &[KeyModifier::Ctrl, KeyModifier::Shift],
            ),
            supports_shift_selection: false,
            requires_editor_focus: true,
            required_feature: None,
        },
        // 23. 多光标：Ctrl+Cmd+G 选中全文全部匹配
        CommandSpec {
            id: CommandId::SelectAllOccurrences,
            group: CommandGroup::MultiCursor,
            title: "选中全部匹配",
            plain_title: None,
            default_binding: kb(
                PhysicalKeyCode::KeyG,
                "G",
                &[KeyModifier::Ctrl, KeyModifier::Meta],
            ),
            supports_shift_selection: false,
            requires_editor_focus: true,
            required_feature: None,
        },
        // 24. AST 与括号：Cmd+E 扩大选区（无 AST 时显示为“扩大选区”）
        CommandSpec {
            id: CommandId::ExpandSelection,
            group: CommandGroup::AstAndBrackets,
            title: "AST 扩大选区",
            plain_title: Some("扩大选区"),
            default_binding: kb(PhysicalKeyCode::KeyE, "E", &[KeyModifier::Meta]),
            supports_shift_selection: false,
            requires_editor_focus: true,
            required_feature: None,
        },
        // 25. AST 与括号：Shift+Cmd+E 缩小选区（无 AST 时显示为“缩小选区”）
        CommandSpec {
            id: CommandId::ShrinkSelection,
            group: CommandGroup::AstAndBrackets,
            title: "AST 缩小选区",
            plain_title: Some("缩小选区"),
            default_binding: kb(
                PhysicalKeyCode::KeyE,
                "E",
                &[KeyModifier::Shift, KeyModifier::Meta],
            ),
            supports_shift_selection: false,
            requires_editor_focus: true,
            required_feature: None,
        },
        // 26. AST 与括号：Cmd+[ 跳到外层左括号
        CommandSpec {
            id: CommandId::JumpToEnclosingOpenBracket,
            group: CommandGroup::AstAndBrackets,
            title: "跳到外层左括号",
            plain_title: None,
            default_binding: kb(PhysicalKeyCode::BracketLeft, "[", &[KeyModifier::Meta]),
            supports_shift_selection: true,
            requires_editor_focus: true,
            required_feature: None,
        },
        // 27. AST 与括号：Shift+Cmd+[ 内收左括号
        CommandSpec {
            id: CommandId::JumpToInnerBracket,
            group: CommandGroup::AstAndBrackets,
            title: "内收左括号",
            plain_title: None,
            default_binding: kb(
                PhysicalKeyCode::BracketLeft,
                "[",
                &[KeyModifier::Shift, KeyModifier::Meta],
            ),
            supports_shift_selection: false,
            requires_editor_focus: true,
            required_feature: None,
        },
        // 28. AST 与括号：Cmd+] 跳到匹配括号
        CommandSpec {
            id: CommandId::JumpToMatchingBracket,
            group: CommandGroup::AstAndBrackets,
            title: "跳到匹配括号",
            plain_title: None,
            default_binding: kb(PhysicalKeyCode::BracketRight, "]", &[KeyModifier::Meta]),
            supports_shift_selection: true,
            requires_editor_focus: true,
            required_feature: None,
        },
        // 29. AST 与括号：Cmd+F12 显示大纲（受 Outline 能力裁剪）
        CommandSpec {
            id: CommandId::ShowOutline,
            group: CommandGroup::AstAndBrackets,
            title: "显示大纲",
            plain_title: None,
            default_binding: kb(PhysicalKeyCode::F12, "F12", &[KeyModifier::Meta]),
            supports_shift_selection: false,
            requires_editor_focus: false,
            required_feature: Some(LanguageFeature::Outline),
        },
        // 30. AST 与括号：Ctrl+Up 跳到上一个大纲条目
        CommandSpec {
            id: CommandId::PrevOutlineItem,
            group: CommandGroup::AstAndBrackets,
            title: "上一个大纲字段",
            plain_title: None,
            default_binding: kb(PhysicalKeyCode::ArrowUp, "↑", &[KeyModifier::Ctrl]),
            supports_shift_selection: false,
            requires_editor_focus: true,
            required_feature: Some(LanguageFeature::Outline),
        },
        // 31. AST 与括号：Ctrl+Down 跳到下一个大纲条目
        CommandSpec {
            id: CommandId::NextOutlineItem,
            group: CommandGroup::AstAndBrackets,
            title: "下一个大纲字段",
            plain_title: None,
            default_binding: kb(PhysicalKeyCode::ArrowDown, "↓", &[KeyModifier::Ctrl]),
            supports_shift_selection: false,
            requires_editor_focus: true,
            required_feature: Some(LanguageFeature::Outline),
        },
        // 32. 查找与替换：Cmd+F 查找
        CommandSpec {
            id: CommandId::OpenFind,
            group: CommandGroup::FindAndReplace,
            title: "查找",
            plain_title: None,
            default_binding: kb(PhysicalKeyCode::KeyF, "F", &[KeyModifier::Meta]),
            supports_shift_selection: false,
            requires_editor_focus: false,
            required_feature: None,
        },
        // 33. 查找与替换：Cmd+R 替换
        CommandSpec {
            id: CommandId::OpenReplace,
            group: CommandGroup::FindAndReplace,
            title: "替换",
            plain_title: None,
            default_binding: kb(PhysicalKeyCode::KeyR, "R", &[KeyModifier::Meta]),
            supports_shift_selection: false,
            requires_editor_focus: false,
            required_feature: None,
        },
    ]
}

// 运行时键位映射配置：保存每条命令的当前绑定与“跳转时同时选中”修饰键
#[derive(Clone, Debug)]
pub struct KeymapConfig {
    // 命令到按键绑定的映射表（缺失代表该命令未绑定快捷键）
    pub bindings: HashMap<CommandId, KeyBinding>,
    // 跳转选中叠加控制符（默认为 Shift，可设为 None 关闭）
    pub selection_modifier: Option<KeyModifier>,
}

impl KeymapConfig {
    // 生成全量默认的 macOS IDEA 快捷键配置
    pub fn default_config() -> Self {
        // 创建哈希表容纳全部 35 条默认绑定
        let mut bindings = HashMap::new();
        // 遍历静态命令表写入默认绑定
        for spec in all_command_specs() {
            bindings.insert(spec.id, spec.default_binding);
        }
        // 返回默认配置，跳转选中修饰键默认为 Shift
        Self {
            bindings,
            selection_modifier: Some(KeyModifier::Shift),
        }
    }

    // 生成空快捷键配置（对应界面“清空全部”按钮）
    pub fn empty() -> Self {
        // 返回无绑定且关闭跳转选中的配置
        Self {
            bindings: HashMap::new(),
            selection_modifier: None,
        }
    }
}

// 快捷键匹配结果：命中的命令以及是否叠加了扩选修饰键
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MatchedCommand {
    // 命中的命令枚举
    pub command_id: CommandId,
    // 是否通过剥离 selection_modifier 触发了扩选模式
    pub extend_selection: bool,
}

// 根据命令 ID 查找静态元信息
pub fn find_spec(specs: &[CommandSpec], id: CommandId) -> Option<&CommandSpec> {
    // 线性检索少量 33 条命令元数据
    specs.iter().find(|s| s.id == id)
}

// 判断命令在当前语言能力集合下是否启用
pub fn is_command_enabled(spec: &CommandSpec, caps: &HashSet<LanguageFeature>) -> bool {
    // 无能力依赖的命令始终启用；有依赖时检查能力集合是否包含
    spec.required_feature
        .map_or(true, |feat| caps.contains(&feat))
}

// 获取命令在当前语言下的展示标题（无 AST 时优先使用 plain_title）
pub fn display_command_title(spec: &CommandSpec, caps: &HashSet<LanguageFeature>) -> &'static str {
    // 若不支持 AST 且存在纯文本替代标题则返回之
    if !caps.contains(&LanguageFeature::Ast) {
        if let Some(plain) = spec.plain_title {
            return plain;
        }
    }
    // 否则返回标准标题
    spec.title
}

// 比较两个按键绑定是否在物理键码与修饰键上完全等价
pub fn is_same_binding(a: &KeyBinding, b: &KeyBinding) -> bool {
    // 键码一致且归一化后的修饰键列表相同
    a.code == b.code && sort_modifiers(&a.modifiers) == sort_modifiers(&b.modifiers)
}

// 判断物理按键事件是否精确匹配指定绑定
fn matches_exact(binding: &KeyBinding, code: PhysicalKeyCode, mods: &[KeyModifier]) -> bool {
    // 比对物理键码与排序后的修饰键集合
    binding.code == code && sort_modifiers(&binding.modifiers) == sort_modifiers(mods)
}

// 判断物理按键事件是否在剥离 selection_modifier 后匹配光标跳转绑定
fn matches_with_selection_modifier(
    binding: &KeyBinding,
    code: PhysicalKeyCode,
    mods: &[KeyModifier],
    sel_mod: KeyModifier,
) -> bool {
    // 键码必须一致
    if binding.code != code {
        return false;
    }
    // 若绑定自身已包含该选中修饰键，则不允许再剥离匹配
    if binding.modifiers.contains(&sel_mod) {
        return false;
    }
    // 事件必须确实按下了该选中修饰键
    if !mods.contains(&sel_mod) {
        return false;
    }
    // 过滤掉选中修饰键后比对剩余修饰键
    let stripped: Vec<KeyModifier> = mods.iter().copied().filter(|&m| m != sel_mod).collect();
    sort_modifiers(&binding.modifiers) == sort_modifiers(&stripped)
}

// 按规范优先级匹配命令：先精确匹配全量绑定，再剥离选中控制符匹配可扩选跳转命令
pub fn match_command(
    config: &KeymapConfig,
    specs: &[CommandSpec],
    caps: &HashSet<LanguageFeature>,
    code: PhysicalKeyCode,
    mods: &[KeyModifier],
) -> Option<MatchedCommand> {
    // 第一轮：精确匹配优先（确保 Shift+Cmd+[ 先命中内收左括号而非 Cmd+[ + Shift）
    for spec in specs {
        // 跳过当前语言未启用的命令
        if !is_command_enabled(spec, caps) {
            continue;
        }
        // 查找该命令当前生效的快捷键绑定
        if let Some(binding) = config.bindings.get(&spec.id) {
            // 命中则返回非扩选命令
            if matches_exact(binding, code, mods) {
                return Some(MatchedCommand {
                    command_id: spec.id,
                    extend_selection: false,
                });
            }
        }
    }

    // 第二轮：剥离跳转选中控制符后匹配 supports_shift_selection 命令
    if let Some(sel_mod) = config.selection_modifier {
        for spec in specs {
            // 仅考虑已启用且允许叠加选区扩选的跳转命令
            if !is_command_enabled(spec, caps) || !spec.supports_shift_selection {
                continue;
            }
            if let Some(binding) = config.bindings.get(&spec.id) {
                if matches_with_selection_modifier(binding, code, mods, sel_mod) {
                    return Some(MatchedCommand {
                        command_id: spec.id,
                        extend_selection: true,
                    });
                }
            }
        }
    }

    // 未命中任何绑定则放行给编辑器默认文本处理
    None
}

// 查找与目标命令在当前启用语言下存在键位冲突的其它命令
pub fn find_conflicts(
    config: &KeymapConfig,
    specs: &[CommandSpec],
    caps: &HashSet<LanguageFeature>,
    target_id: CommandId,
) -> Vec<CommandId> {
    // 查找目标命令规范与绑定，若未启用或未绑定则无冲突
    let Some(target_spec) = find_spec(specs, target_id) else {
        return Vec::new();
    };
    if !is_command_enabled(target_spec, caps) {
        return Vec::new();
    }
    let Some(target_binding) = config.bindings.get(&target_id) else {
        return Vec::new();
    };
    // 收集所有同样已启用且绑定完全相同的其他命令
    specs
        .iter()
        .filter(|spec| {
            spec.id != target_id
                && is_command_enabled(spec, caps)
                && config
                    .bindings
                    .get(&spec.id)
                    .is_some_and(|b| is_same_binding(b, target_binding))
        })
        .map(|spec| spec.id)
        .collect()
}

// 判断物理键码是否属于单独修饰键（录制快捷键时应忽略单独按下修饰键）
pub fn is_modifier_key(code: PhysicalKeyCode) -> bool {
    // 匹配左右 Shift/Ctrl/Alt/Super 与 Fn 键
    matches!(
        code,
        PhysicalKeyCode::ShiftLeft
            | PhysicalKeyCode::ShiftRight
            | PhysicalKeyCode::ControlLeft
            | PhysicalKeyCode::ControlRight
            | PhysicalKeyCode::AltLeft
            | PhysicalKeyCode::AltRight
            | PhysicalKeyCode::SuperLeft
            | PhysicalKeyCode::SuperRight
            | PhysicalKeyCode::Fn
            | PhysicalKeyCode::FnLock
    )
}

// 将物理键码转换为简洁直观的键帽标签
pub fn physical_key_label(code: PhysicalKeyCode) -> Option<&'static str> {
    // 将常用物理键码映射到短文本标签
    use PhysicalKeyCode::*;
    let label = match code {
        KeyA => "A",
        KeyB => "B",
        KeyC => "C",
        KeyD => "D",
        KeyE => "E",
        KeyF => "F",
        KeyG => "G",
        KeyH => "H",
        KeyI => "I",
        KeyJ => "J",
        KeyK => "K",
        KeyL => "L",
        KeyM => "M",
        KeyN => "N",
        KeyO => "O",
        KeyP => "P",
        KeyQ => "Q",
        KeyR => "R",
        KeyS => "S",
        KeyT => "T",
        KeyU => "U",
        KeyV => "V",
        KeyW => "W",
        KeyX => "X",
        KeyY => "Y",
        KeyZ => "Z",
        Digit0 => "0",
        Digit1 => "1",
        Digit2 => "2",
        Digit3 => "3",
        Digit4 => "4",
        Digit5 => "5",
        Digit6 => "6",
        Digit7 => "7",
        Digit8 => "8",
        Digit9 => "9",
        F1 => "F1",
        F2 => "F2",
        F3 => "F3",
        F4 => "F4",
        F5 => "F5",
        F6 => "F6",
        F7 => "F7",
        F8 => "F8",
        F9 => "F9",
        F10 => "F10",
        F11 => "F11",
        F12 => "F12",
        Escape => "⎋",
        Enter | NumpadEnter => "↩",
        Tab => "⇥",
        Space => "Space",
        Backspace => "⌫",
        Delete => "⌦",
        ArrowLeft => "←",
        ArrowRight => "→",
        ArrowUp => "↑",
        ArrowDown => "↓",
        Home => "↖",
        End => "↘",
        PageUp => "⇞",
        PageDown => "⇟",
        BracketLeft => "[",
        BracketRight => "]",
        Slash => "/",
        Backslash => "\\",
        Semicolon => ";",
        Quote => "'",
        Comma => ",",
        Period => ".",
        Minus => "-",
        Equal => "=",
        Backquote => "`",
        _ => return None,
    };
    // 返回静态键帽字符串
    Some(label)
}

// 根据物理按键构造新的 KeyBinding（返回 None 表示不支持的键位）
pub fn binding_from_physical(code: PhysicalKeyCode, mods: Mods) -> Option<KeyBinding> {
    // 忽略纯修饰键自身
    if is_modifier_key(code) {
        return None;
    }
    // 查找该物理键的显示标签
    let label = physical_key_label(code)?;
    // 转换物理 Enter 小键盘键为标准 Enter 以保持匹配一致
    let normalized_code = if code == PhysicalKeyCode::NumpadEnter {
        PhysicalKeyCode::Enter
    } else {
        code
    };
    // 返回新绑定实例
    Some(KeyBinding {
        code: normalized_code,
        key_label: label,
        modifiers: mods_to_modifiers(mods),
    })
}

// 返回修饰键对应的 macOS 图标符号
pub const fn modifier_symbol(m: KeyModifier) -> &'static str {
    // 分别返回 ⌃、⌥、⇧、⌘ 符号
    match m {
        KeyModifier::Ctrl => "⌃",
        KeyModifier::Alt => "⌥",
        KeyModifier::Shift => "⇧",
        KeyModifier::Meta => "⌘",
    }
}

// 将 KeyBinding 格式化为渲染键帽数组（供 rune_kit::Keybind 使用）
pub fn binding_keycaps(binding: &KeyBinding) -> Vec<String> {
    // 按标准修饰键顺序生成符号键帽
    let mut caps: Vec<String> = sort_modifiers(&binding.modifiers)
        .into_iter()
        .map(|m| modifier_symbol(m).to_owned())
        .collect();
    // 末尾追加主键帽标签
    caps.push(binding.key_label.to_owned());
    // 返回键帽数组
    caps
}

// 将 KeyBinding 格式化为单行紧凑字符串（如 "⇧⌘J"）
pub fn format_binding_text(binding: &KeyBinding) -> String {
    // 拼接全部键帽文本
    binding_keycaps(binding).join("")
}

// 返回“跳转时同时选中”下拉选项展示文本
pub fn format_selection_modifier(m: Option<KeyModifier>) -> &'static str {
    // 按选定修饰键返回中文与符号组合标签
    match m {
        Some(KeyModifier::Shift) => "⇧ Shift",
        Some(KeyModifier::Ctrl) => "⌃ Ctrl",
        Some(KeyModifier::Alt) => "⌥ Alt",
        Some(KeyModifier::Meta) => "⌘ Cmd",
        None => "无（关闭）",
    }
}

// 将命令枚举映射为稳定的 camelCase JSON 键名
pub const fn command_id_slug(id: CommandId) -> &'static str {
    // 严格对应 Behavior Spec 的 35 条命令标识名
    match id {
        CommandId::CollapseToSingleCursor => "collapseToSingleCursor",
        CommandId::MoveToLineStart => "moveToLineStart",
        CommandId::MoveToLineEnd => "moveToLineEnd",
        CommandId::MoveToFileStart => "moveToFileStart",
        CommandId::MoveToFileEnd => "moveToFileEnd",
        CommandId::MoveWordLeft => "moveWordLeft",
        CommandId::MoveWordRight => "moveWordRight",
        CommandId::GotoLine => "gotoLine",
        CommandId::Copy => "copy",
        CommandId::Cut => "cut",
        CommandId::DeleteLine => "deleteLine",
        CommandId::DuplicateLine => "duplicateLine",
        CommandId::SplitLine => "splitLine",
        CommandId::JoinLines => "joinLines",
        CommandId::InsertLineBelow => "insertLineBelow",
        CommandId::InsertLineAbove => "insertLineAbove",
        CommandId::MoveLineUp => "moveLineUp",
        CommandId::MoveLineDown => "moveLineDown",
        CommandId::ToggleLineComment => "toggleLineComment",
        CommandId::FormatCode => "formatCode",
        CommandId::CloneCaretBelow => "cloneCaretBelow",
        CommandId::CloneCaretAbove => "cloneCaretAbove",
        CommandId::SelectNextOccurrence => "selectNextOccurrence",
        CommandId::UnselectOccurrence => "unselectOccurrence",
        CommandId::SelectAllOccurrences => "selectAllOccurrences",
        CommandId::ExpandSelection => "expandSelection",
        CommandId::ShrinkSelection => "shrinkSelection",
        CommandId::JumpToEnclosingOpenBracket => "jumpToEnclosingOpenBracket",
        CommandId::JumpToInnerBracket => "jumpToInnerBracket",
        CommandId::JumpToMatchingBracket => "jumpToMatchingBracket",
        CommandId::ShowOutline => "showOutline",
        CommandId::PrevOutlineItem => "prevOutlineItem",
        CommandId::NextOutlineItem => "nextOutlineItem",
        CommandId::OpenFind => "openFind",
        CommandId::OpenReplace => "openReplace",
    }
}

// 从 JSON 键名还原命令枚举
pub fn command_id_from_slug(slug: &str) -> Option<CommandId> {
    // 匹配所有 35 条规范命令名
    match slug {
        "collapseToSingleCursor" => Some(CommandId::CollapseToSingleCursor),
        "moveToLineStart" => Some(CommandId::MoveToLineStart),
        "moveToLineEnd" => Some(CommandId::MoveToLineEnd),
        "moveToFileStart" => Some(CommandId::MoveToFileStart),
        "moveToFileEnd" => Some(CommandId::MoveToFileEnd),
        "moveWordLeft" => Some(CommandId::MoveWordLeft),
        "moveWordRight" => Some(CommandId::MoveWordRight),
        "gotoLine" => Some(CommandId::GotoLine),
        "copy" => Some(CommandId::Copy),
        "cut" => Some(CommandId::Cut),
        "deleteLine" => Some(CommandId::DeleteLine),
        "duplicateLine" => Some(CommandId::DuplicateLine),
        "splitLine" => Some(CommandId::SplitLine),
        "joinLines" => Some(CommandId::JoinLines),
        "insertLineBelow" => Some(CommandId::InsertLineBelow),
        "insertLineAbove" => Some(CommandId::InsertLineAbove),
        "moveLineUp" => Some(CommandId::MoveLineUp),
        "moveLineDown" => Some(CommandId::MoveLineDown),
        "toggleLineComment" => Some(CommandId::ToggleLineComment),
        "formatCode" => Some(CommandId::FormatCode),
        "cloneCaretBelow" => Some(CommandId::CloneCaretBelow),
        "cloneCaretAbove" => Some(CommandId::CloneCaretAbove),
        "selectNextOccurrence" => Some(CommandId::SelectNextOccurrence),
        "unselectOccurrence" => Some(CommandId::UnselectOccurrence),
        "selectAllOccurrences" => Some(CommandId::SelectAllOccurrences),
        "expandSelection" => Some(CommandId::ExpandSelection),
        "shrinkSelection" => Some(CommandId::ShrinkSelection),
        "jumpToEnclosingOpenBracket" => Some(CommandId::JumpToEnclosingOpenBracket),
        "jumpToInnerBracket" => Some(CommandId::JumpToInnerBracket),
        "jumpToMatchingBracket" => Some(CommandId::JumpToMatchingBracket),
        "showOutline" => Some(CommandId::ShowOutline),
        "prevOutlineItem" => Some(CommandId::PrevOutlineItem),
        "nextOutlineItem" => Some(CommandId::NextOutlineItem),
        "openFind" => Some(CommandId::OpenFind),
        "openReplace" => Some(CommandId::OpenReplace),
        _ => None,
    }
}

// 修饰键与 JSON 字符串的双向转换
const fn modifier_slug(m: KeyModifier) -> &'static str {
    // 返回小写修饰键名
    match m {
        KeyModifier::Ctrl => "ctrl",
        KeyModifier::Alt => "alt",
        KeyModifier::Shift => "shift",
        KeyModifier::Meta => "meta",
    }
}

// 从 JSON 字符串解析修饰键枚举
fn modifier_from_slug(s: &str) -> Option<KeyModifier> {
    // 匹配小写修饰键标识
    match s {
        "ctrl" => Some(KeyModifier::Ctrl),
        "alt" => Some(KeyModifier::Alt),
        "shift" => Some(KeyModifier::Shift),
        "meta" => Some(KeyModifier::Meta),
        _ => None,
    }
}

// 物理键码序列化字符串表（用于 keymap.json 持久化）
const PHYSICAL_CODE_SLUGS: &[(PhysicalKeyCode, &str)] = {
    use PhysicalKeyCode::*;
    &[
        (KeyA, "KeyA"),
        (KeyB, "KeyB"),
        (KeyC, "KeyC"),
        (KeyD, "KeyD"),
        (KeyE, "KeyE"),
        (KeyF, "KeyF"),
        (KeyG, "KeyG"),
        (KeyH, "KeyH"),
        (KeyI, "KeyI"),
        (KeyJ, "KeyJ"),
        (KeyK, "KeyK"),
        (KeyL, "KeyL"),
        (KeyM, "KeyM"),
        (KeyN, "KeyN"),
        (KeyO, "KeyO"),
        (KeyP, "KeyP"),
        (KeyQ, "KeyQ"),
        (KeyR, "KeyR"),
        (KeyS, "KeyS"),
        (KeyT, "KeyT"),
        (KeyU, "KeyU"),
        (KeyV, "KeyV"),
        (KeyW, "KeyW"),
        (KeyX, "KeyX"),
        (KeyY, "KeyY"),
        (KeyZ, "KeyZ"),
        (Digit0, "Digit0"),
        (Digit1, "Digit1"),
        (Digit2, "Digit2"),
        (Digit3, "Digit3"),
        (Digit4, "Digit4"),
        (Digit5, "Digit5"),
        (Digit6, "Digit6"),
        (Digit7, "Digit7"),
        (Digit8, "Digit8"),
        (Digit9, "Digit9"),
        (F1, "F1"),
        (F2, "F2"),
        (F3, "F3"),
        (F4, "F4"),
        (F5, "F5"),
        (F6, "F6"),
        (F7, "F7"),
        (F8, "F8"),
        (F9, "F9"),
        (F10, "F10"),
        (F11, "F11"),
        (F12, "F12"),
        (Escape, "Escape"),
        (Enter, "Enter"),
        (Tab, "Tab"),
        (Space, "Space"),
        (Backspace, "Backspace"),
        (Delete, "Delete"),
        (ArrowLeft, "ArrowLeft"),
        (ArrowRight, "ArrowRight"),
        (ArrowUp, "ArrowUp"),
        (ArrowDown, "ArrowDown"),
        (Home, "Home"),
        (End, "End"),
        (PageUp, "PageUp"),
        (PageDown, "PageDown"),
        (BracketLeft, "BracketLeft"),
        (BracketRight, "BracketRight"),
        (Slash, "Slash"),
        (Backslash, "Backslash"),
        (Semicolon, "Semicolon"),
        (Quote, "Quote"),
        (Comma, "Comma"),
        (Period, "Period"),
        (Minus, "Minus"),
        (Equal, "Equal"),
        (Backquote, "Backquote"),
    ]
};

// 将物理键码转为可持久化的标准键名
fn physical_code_slug(code: PhysicalKeyCode) -> Option<&'static str> {
    // 查表返回静态键名
    PHYSICAL_CODE_SLUGS
        .iter()
        .find(|&&(c, _)| c == code)
        .map(|&(_, name)| name)
}

// 从 JSON 键名还原物理键码
fn physical_code_from_slug(slug: &str) -> Option<PhysicalKeyCode> {
    // 查表返回对应的 PhysicalKeyCode
    PHYSICAL_CODE_SLUGS
        .iter()
        .find(|&&(_, name)| name == slug)
        .map(|&(c, _)| c)
}

// 定位当前仓库根目录下的 keymap.json 路径（优先向上查找 Cargo.toml，兜底使用编译期清单元目录）
pub fn repo_keymap_path() -> PathBuf {
    // 从当前工作目录逐级向上探测 Cargo.toml 所在根目录
    if let Ok(mut dir) = std::env::current_dir() {
        loop {
            if dir.join("Cargo.toml").is_file() {
                return dir.join("keymap.json");
            }
            if !dir.pop() {
                break;
            }
        }
    }
    // 工作目录不在仓库内时，回退到 CARGO_MANIFEST_DIR 对应的仓库根目录
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("keymap.json")
}

impl KeymapConfig {
    // 将当前快捷键配置序列化为美观的 JSON 字符串
    pub fn to_json_pretty(&self) -> String {
        // 按静态命令顺序稳定输出，便于人工阅读与版本对比
        let mut bindings_map = Map::new();
        for spec in all_command_specs() {
            if let Some(binding) = self.bindings.get(&spec.id) {
                if let Some(code_str) = physical_code_slug(binding.code) {
                    let mods: Vec<Value> = sort_modifiers(&binding.modifiers)
                        .into_iter()
                        .map(|m| Value::String(modifier_slug(m).to_owned()))
                        .collect();
                    bindings_map.insert(
                        command_id_slug(spec.id).to_owned(),
                        json!({
                            "code": code_str,
                            "keyLabel": binding.key_label,
                            "modifiers": mods,
                        }),
                    );
                }
            }
        }
        // 写入跳转选中控制符与绑定表
        let sel_mod_val = match self.selection_modifier {
            Some(m) => Value::String(modifier_slug(m).to_owned()),
            None => Value::Null,
        };
        let root = json!({
            "selectionModifier": sel_mod_val,
            "bindings": Value::Object(bindings_map),
        });
        serde_json::to_string_pretty(&root).unwrap_or_else(|_| "{}".to_owned())
    }

    // 从 JSON 字符串解析快捷键配置（缺失或格式无效时安全回退）
    pub fn from_json_str(raw: &str) -> Option<Self> {
        // 解析顶层 JSON 对象
        let root: Value = serde_json::from_str(raw).ok()?;
        let obj = root.as_object()?;
        // 读取跳转选中修饰键（支持 null 关闭）
        let selection_modifier = match obj.get("selectionModifier") {
            Some(Value::String(s)) => modifier_from_slug(s),
            Some(Value::Null) => None,
            _ => Some(KeyModifier::Shift),
        };
        // 读取全部命令绑定条目
        let mut bindings = HashMap::new();
        if let Some(Value::Object(bmap)) = obj.get("bindings") {
            for (cmd_slug, item) in bmap {
                let Some(cmd_id) = command_id_from_slug(cmd_slug) else {
                    continue;
                };
                let Some(item_obj) = item.as_object() else {
                    continue;
                };
                let Some(code_str) = item_obj.get("code").and_then(Value::as_str) else {
                    continue;
                };
                let Some(code) = physical_code_from_slug(code_str) else {
                    continue;
                };
                let Some(key_label) = physical_key_label(code) else {
                    continue;
                };
                let mods: Vec<KeyModifier> = item_obj
                    .get("modifiers")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .filter_map(modifier_from_slug)
                            .collect()
                    })
                    .unwrap_or_default();
                bindings.insert(
                    cmd_id,
                    KeyBinding {
                        code,
                        key_label,
                        modifiers: sort_modifiers(&mods),
                    },
                );
            }
        }
        Some(Self {
            bindings,
            selection_modifier,
        })
    }

    // 从指定文件路径读取快捷键配置；不存在或损坏时回退默认配置
    pub fn load_from_path(path: &Path) -> Self {
        // 读取文本并解析 JSON，失败则使用默认快捷键配置
        fs::read_to_string(path)
            .ok()
            .and_then(|raw| Self::from_json_str(&raw))
            .unwrap_or_else(Self::default_config)
    }

    // 将快捷键配置写入指定路径
    pub fn save_to_path(&self, path: &Path) {
        // 序列化为格式化 JSON 并写入文件（附带末尾换行）
        let mut content = self.to_json_pretty();
        content.push('\n');
        let _ = fs::write(path, content);
    }

    // 从仓库根目录 keymap.json 加载快捷键配置
    pub fn load_from_repo() -> Self {
        // 解析仓库内配置文件路径并加载
        Self::load_from_path(&repo_keymap_path())
    }

    // 将当前快捷键配置持久化到仓库根目录 keymap.json
    pub fn save_to_repo(&self) {
        // 解析仓库内配置文件路径并保存
        self.save_to_path(&repo_keymap_path());
    }
}
