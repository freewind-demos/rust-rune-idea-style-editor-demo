// 引入静态线程安全单次初始化容器，用于缓存亮暗两套 Kit 主题令牌
use std::sync::OnceLock;
// 引入 Rune 核心布局、颜色、元素、按键与交互原语
use rune::{col, el, oklcha, row, text, Color, Cx, El, Key, PhysicalKeyCode, ScrollSpec, Span, Tx};
// 引入 Rune-Kit 组件库构建主编辑器、按钮、输入框、下拉选择器、键帽与弹窗
use rune_kit::{
    Badge, BadgeVariant, Button, ButtonVariant, CodeEditor, ControlSize, Dialog, Divider, Keybind,
    KeybindVariant, Kit, ScrollBar, ScrollBarStyle, Select, SelectAppearance, TextInput,
};

// 引入快捷键格式化、冲突检测与分组工具
use crate::keymap::{
    binding_keycaps, display_command_title, find_conflicts, format_binding_text,
    format_selection_modifier, is_command_enabled, is_same_binding, COMMAND_GROUP_ORDER,
};
// 引入应用状态与固定元素键名常量
use crate::state::{
    EditorAppState, KEY_CODE_EDITOR, KEY_GOTO_INPUT, KEY_OUTLINE_DIALOG, KEY_REPLACE_INPUT,
    KEY_SEARCH_INPUT,
};
// 引入核心数据类型
use crate::types::{
    ActiveOverlay, CommandId, CommandSpec, KeyBinding, KeyModifier, LanguageFeature, LanguageId,
};

// 跳转选中控制符可选列表（含关闭项）
const SELECTION_MOD_OPTIONS: &[&str] = &["⇧ Shift", "⌃ Ctrl", "⌥ Alt", "⌘ Cmd", "无（关闭）"];

// 取消选区/多光标预设选项名称列表
const CANCEL_PRESET_LABELS: &[&str] = &["⎋ Esc", "⌃⎋", "⌥⎋", "⇧⎋", "无（关闭）"];

// 根据选项文字解析对应的跳转选中修饰键
fn parse_selection_modifier(label: &str) -> Option<KeyModifier> {
    // 匹配中文/符号标签到修饰键枚举
    match label {
        "⇧ Shift" => Some(KeyModifier::Shift),
        "⌃ Ctrl" => Some(KeyModifier::Ctrl),
        "⌥ Alt" => Some(KeyModifier::Alt),
        "⌘ Cmd" => Some(KeyModifier::Meta),
        _ => None,
    }
}

// 根据取消键预设名称构造对应物理快捷键绑定
fn cancel_preset_binding(label: &str) -> Option<KeyBinding> {
    // 匹配预设选项到 Escape 组合键
    let mods = match label {
        "⎋ Esc" => vec![],
        "⌃⎋" => vec![KeyModifier::Ctrl],
        "⌥⎋" => vec![KeyModifier::Alt],
        "⇧⎋" => vec![KeyModifier::Shift],
        _ => return None,
    };
    Some(KeyBinding {
        code: PhysicalKeyCode::Escape,
        key_label: "⎋",
        modifiers: mods,
    })
}

// 计算当前取消键绑定对应的下拉选项展示文本
fn current_cancel_preset_label(binding: Option<&KeyBinding>) -> &'static str {
    // 无绑定则显示关闭项
    let Some(b) = binding else {
        return "无（关闭）";
    };
    // 在四个预设中匹配相同按键组合
    for &label in CANCEL_PRESET_LABELS {
        if let Some(preset) = cancel_preset_binding(label) {
            if is_same_binding(b, &preset) {
                return label;
            }
        }
    }
    "⎋ Esc"
}

// 获取或懒加载亮色/暗色中性 Kit 主题令牌集合
fn get_kit(dark: bool) -> &'static Kit {
    // 分别缓存暗色与亮色 Kit 实例避免每帧重建
    static DARK_KIT: OnceLock<Kit> = OnceLock::new();
    static LIGHT_KIT: OnceLock<Kit> = OnceLock::new();
    if dark {
        DARK_KIT.get_or_init(|| Kit::neutral(true))
    } else {
        LIGHT_KIT.get_or_init(|| Kit::neutral(false))
    }
}

// 构建整棵桌面应用界面元素树（顶部工具栏 + 可选浮层条 + 主工作区 + 弹窗层）
pub fn build_view(s: &EditorAppState, _cx: &mut Cx<EditorAppState>) -> El {
    // 解析当前主题令牌并准备根浮层列表
    let k = get_kit(s.dark_mode);
    let mut overlays: Vec<El> = Vec::new();

    // 组装顶部极简状态与操作栏
    let top_bar = build_top_bar(s, k, &mut overlays);

    // 按当前激活浮层上下文拼装查找替换条或跳转行条
    let mut center_col = col().key("center-col").grow(1.0).shrink().min_w(0.0).min_h(0.0).gap(6.0);
    match s.active_overlay {
        ActiveOverlay::Find | ActiveOverlay::Replace => {
            center_col = center_col.child(build_search_bar(s, k));
        }
        ActiveOverlay::GotoLine => {
            center_col = center_col.child(build_goto_line_bar(s, k));
        }
        ActiveOverlay::None | ActiveOverlay::Outline => {}
    }
    // 放入左侧代码编辑器主体
    center_col = center_col.child(build_editor_pane(s, k));

    // 主工作区横向排列：左侧代码编辑器 + 右侧快捷键设定与执行面板
    let workspace = row()
        .key("workspace")
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .w_full()
        .gap(10.0)
        .child(center_col)
        .child(build_keymap_sidebar(s, k, &mut overlays));

    // 若大纲弹窗开启则向 root overlays 推送模态浮层
    if s.active_overlay == ActiveOverlay::Outline {
        build_outline_dialog(s, k, &mut overlays);
    }

    // 组合完整窗口根容器并挂载所有弹出浮层
    let frame = col()
        .key("app-root")
        .w_full()
        .h_full()
        .padding(10.0)
        .gap(8.0)
        .fill(k.c.page)
        .child(top_bar)
        .child(workspace);

    rune_kit::root(frame, overlays)
}

// 构建顶部极简状态与操作栏：行列号、光标数、AST 节点、最近动作、语言切换与工具按钮
fn build_top_bar(s: &EditorAppState, k: &Kit, overlays: &mut Vec<El>) -> El {
    // 采集实时指标
    let (line, col_num) = s.primary_line_col_1based();
    let caret_count = s.current_selections().len();
    let ast_label = s.current_ast_node_label();
    let supports_ast = s.capabilities.contains(&LanguageFeature::Ast);
    let supports_outline = s.capabilities.contains(&LanguageFeature::Outline);

    // 构造语言选项文本数组
    let lang_options: Vec<&str> = LanguageId::ALL.iter().map(|l| l.label()).collect();
    let lang_select = Select::new("lang-select", &lang_options)
        .appearance(SelectAppearance::Field)
        .width(124.0)
        .current(Some(s.language.label()))
        .open(s.lang_select_open)
        .on_toggle(|s: &mut EditorAppState| {
            s.lang_select_open = !s.lang_select_open;
            s.sel_mod_select_open = false;
            s.cancel_select_open = false;
        })
        .on_close(|s: &mut EditorAppState| {
            s.lang_select_open = false;
        })
        .on_choose(|s: &mut EditorAppState, val: &str, tx: &mut Tx| {
            if let Some(&picked) = LanguageId::ALL.iter().find(|l| l.label() == val) {
                s.switch_language(picked, Some(tx));
            }
        })
        .build(k, overlays);

    // 多光标时将光标计数徽章切换为强调色
    let cursor_variant = if caret_count > 1 {
        BadgeVariant::Accent
    } else {
        BadgeVariant::Neutral
    };

    // 组装顶部水平条
    let mut bar = row()
        .key("top-bar")
        .w_full()
        .h(38.0)
        .px(10.0)
        .gap(8.0)
        .center_y()
        .radius(k.radius.md)
        .fill(k.c.layer_01)
        .border(1.0, k.c.border_weak)
        // 行列号读数
        .child(
            text(format!("Ln {line}, Col {col_num}"))
                .font(k.ty.ui_compact)
                .color(k.c.text_base),
        )
        // 活动光标数量徽章
        .child(Badge::new(format!("光标 {caret_count}")).variant(cursor_variant).build(k))
        // 当前光标所在 AST 节点类型或文本区间徽章
        .child(
            Badge::new(if supports_ast {
                format!("AST: {ast_label}")
            } else {
                format!("区间: {ast_label}")
            })
            .variant(BadgeVariant::Neutral)
            .build(k),
        )
        // 最近一次执行的命令或编辑状态
        .child(
            text(s.last_action.clone())
                .font(k.ty.small)
                .color(k.c.text_muted),
        )
        // 中间弹性占位撑开左右区域
        .child(el().grow(1.0))
        // 语言下拉切换器
        .child(lang_select);

    // 当语言具备大纲能力时显示“大纲”按钮
    if supports_outline {
        bar = bar.child(
            Button::new("大纲")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Small)
                .on_press_tx(|s: &mut EditorAppState, tx: &mut Tx| {
                    s.execute_command(CommandId::ShowOutline, false, true, Some(tx));
                })
                .build(k),
        );
    }

    // 补充查找、替换、重置与主题切换按钮
    bar.child(
        Button::new("查找")
            .variant(ButtonVariant::Outline)
            .control_size(ControlSize::Small)
            .on_press_tx(|s: &mut EditorAppState, tx: &mut Tx| {
                s.execute_command(CommandId::OpenFind, false, true, Some(tx));
            })
            .build(k),
    )
    .child(
        Button::new("替换")
            .variant(ButtonVariant::Outline)
            .control_size(ControlSize::Small)
            .on_press_tx(|s: &mut EditorAppState, tx: &mut Tx| {
                s.execute_command(CommandId::OpenReplace, false, true, Some(tx));
            })
            .build(k),
    )
    .child(
        Button::new("重置")
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Small)
            .on_press_tx(|s: &mut EditorAppState, tx: &mut Tx| {
                s.reset_sample(Some(tx));
            })
            .build(k),
    )
    .child(
        Button::new(if s.dark_mode { "亮色" } else { "暗色" })
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Small)
            .on_press(|s: &mut EditorAppState| {
                s.dark_mode = !s.dark_mode;
            })
            .build(k),
    )
}

// 构建内嵌查找与替换条（支持实时计数、上下跳转、Enter/Shift+Enter、单条/全部替换）
fn build_search_bar(s: &EditorAppState, k: &Kit) -> El {
    // 计算实时查找匹配数与计数文本
    let matches = s.search_matches();
    let count = matches.len();
    let is_replace = s.active_overlay == ActiveOverlay::Replace;
    let count_text = if s.search_edit.text.is_empty() {
        "0 / 0".to_owned()
    } else if count == 0 {
        "无匹配".to_owned()
    } else {
        format!("{} / {}", s.active_search_index.unwrap_or(0) + 1, count)
    };

    // 查找输入框
    let find_input = TextInput::new(&s.search_edit)
        .placeholder("查找...")
        .width(Some(240.0))
        .on_edit(|s: &mut EditorAppState| &mut s.search_edit)
        .on_change(|s: &mut EditorAppState, _| {
            s.on_search_query_changed();
        })
        .on_key(|s: &mut EditorAppState, ev, tx| match ev.key {
            Key::Enter => {
                s.step_search_match(!ev.mods.shift);
                true
            }
            Key::Escape => {
                s.close_overlay(Some(tx));
                true
            }
            _ => false,
        })
        .build(k)
        .key(KEY_SEARCH_INPUT);

    // 查找主行
    let find_row = row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(find_input)
        .child(
            text(count_text)
                .font(k.ty.small_medium)
                .color(k.c.text_muted),
        )
        .child(
            Button::new("↑")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Small)
                .disabled(count == 0)
                .on_press(|s: &mut EditorAppState| {
                    s.step_search_match(false);
                })
                .build(k),
        )
        .child(
            Button::new("↓")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Small)
                .disabled(count == 0)
                .on_press(|s: &mut EditorAppState| {
                    s.step_search_match(true);
                })
                .build(k),
        )
        .child(
            Button::new("替换")
                .variant(if is_replace {
                    ButtonVariant::Contrast
                } else {
                    ButtonVariant::Outline
                })
                .control_size(ControlSize::Small)
                .on_press(|s: &mut EditorAppState| {
                    s.active_overlay = if s.active_overlay == ActiveOverlay::Replace {
                        ActiveOverlay::Find
                    } else {
                        ActiveOverlay::Replace
                    };
                })
                .build(k),
        )
        .child(el().grow(1.0))
        .child(
            Button::new("✕")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press_tx(|s: &mut EditorAppState, tx: &mut Tx| {
                    s.close_overlay(Some(tx));
                })
                .build(k),
        );

    // 构建容器并按需附加替换输入行
    let mut panel = col()
        .key("search-bar")
        .w_full()
        .padding(8.0)
        .gap(6.0)
        .radius(k.radius.md)
        .fill(k.c.layer_01)
        .border(1.0, k.c.border_weak)
        .child(find_row);

    if is_replace {
        let replace_input = TextInput::new(&s.replace_edit)
            .placeholder("替换为...")
            .width(Some(240.0))
            .on_edit(|s: &mut EditorAppState| &mut s.replace_edit)
            .on_key(|s: &mut EditorAppState, ev, tx| match ev.key {
                Key::Enter => {
                    s.replace_current_match();
                    true
                }
                Key::Escape => {
                    s.close_overlay(Some(tx));
                    true
                }
                _ => false,
            })
            .build(k)
            .key(KEY_REPLACE_INPUT);

        let replace_row = row()
            .w_full()
            .gap(6.0)
            .center_y()
            .child(replace_input)
            .child(
                Button::new("替换当前")
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Small)
                    .disabled(count == 0)
                    .on_press(|s: &mut EditorAppState| {
                        s.replace_current_match();
                    })
                    .build(k),
            )
            .child(
                Button::new("全部替换")
                    .variant(ButtonVariant::Contrast)
                    .control_size(ControlSize::Small)
                    .disabled(count == 0)
                    .on_press(|s: &mut EditorAppState| {
                        s.replace_all();
                    })
                    .build(k),
            );
        panel = panel.child(replace_row);
    }

    panel
}

// 构建内嵌跳转到指定行输入条（支持 "行" 与 "行:列"）
fn build_goto_line_bar(s: &EditorAppState, k: &Kit) -> El {
    // 读取总行数用于提示范围
    let total = s.total_lines();
    let goto_input = TextInput::new(&s.goto_edit)
        .placeholder(format!("1 ~ {total}（如 18 或 18:5）"))
        .width(Some(180.0))
        .on_edit(|s: &mut EditorAppState| &mut s.goto_edit)
        .on_key(|s: &mut EditorAppState, ev, tx| match ev.key {
            Key::Enter => {
                s.submit_goto_line(Some(tx));
                true
            }
            Key::Escape => {
                s.close_overlay(Some(tx));
                true
            }
            _ => false,
        })
        .build(k)
        .key(KEY_GOTO_INPUT);

    row()
        .key("goto-line-bar")
        .w_full()
        .padding(8.0)
        .gap(8.0)
        .center_y()
        .radius(k.radius.md)
        .fill(k.c.layer_01)
        .border(1.0, k.c.border_weak)
        .child(text("行:列").font(k.ty.small_medium).color(k.c.text_base))
        .child(goto_input)
        .child(
            text(format!("共 {total} 行"))
                .font(k.ty.small)
                .color(k.c.text_muted),
        )
        .child(
            Button::new("跳转")
                .variant(ButtonVariant::Contrast)
                .control_size(ControlSize::Small)
                .on_press_tx(|s: &mut EditorAppState, tx: &mut Tx| {
                    s.submit_goto_line(Some(tx));
                })
                .build(k),
        )
        .child(el().grow(1.0))
        .child(
            Button::new("✕")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press_tx(|s: &mut EditorAppState, tx: &mut Tx| {
                    s.close_overlay(Some(tx));
                })
                .build(k),
        )
}

// 构建左侧 CodeEditor 编辑区（融合语法高亮、同词高亮、搜索匹配高亮与配对括号高亮）
fn build_editor_pane(s: &EditorAppState, k: &Kit) -> El {
    // 收集除语法外的高亮装饰区间（同词、搜索匹配、配对括号）
    let mut extra_spans: Vec<Span> = Vec::new();
    let occ_bg = if s.dark_mode {
        oklcha(0.65, 0.14, 240.0, 0.24)
    } else {
        oklcha(0.62, 0.16, 240.0, 0.18)
    };
    for r in s.active_occurrence_ranges() {
        if !r.is_empty() {
            extra_spans.push(Span::new(r.start, r.end).bg(occ_bg, 1.0));
        }
    }

    // 叠加查找匹配背景色及当前命中项强调背景色
    let search_bg = if s.dark_mode {
        oklcha(0.72, 0.14, 80.0, 0.28)
    } else {
        oklcha(0.80, 0.16, 80.0, 0.35)
    };
    let active_search_bg = if s.dark_mode {
        oklcha(0.75, 0.18, 60.0, 0.55)
    } else {
        oklcha(0.72, 0.20, 60.0, 0.50)
    };
    for (idx, r) in s.search_matches().into_iter().enumerate() {
        let color = if s.active_search_index == Some(idx) {
            active_search_bg
        } else {
            search_bg
        };
        extra_spans.push(Span::new(r.start, r.end).bg(color, 1.0));
    }

    // 叠加基于 AST 非代码区间过滤的配对括号高亮
    if let Some((open_off, close_off)) = s.active_bracket_pair() {
        let bracket_bg = if s.dark_mode {
            oklcha(0.72, 0.14, 175.0, 0.34)
        } else {
            oklcha(0.66, 0.16, 175.0, 0.28)
        };
        extra_spans.push(Span::new(open_off, open_off + 1).bg(bracket_bg, 1.0));
        extra_spans.push(Span::new(close_off, close_off + 1).bg(bracket_bg, 1.0));
    }

    // 按当前语言选择合适制表符缩进宽度
    let tab_width = match s.language {
        LanguageId::TypeScript => 2,
        _ => 4,
    };

    // 构建 rune-kit CodeEditor 并绑定到 s.edit
    let editor = CodeEditor::new(&s.edit)
        .language_opt(s.language.syntax_lang().map(str::to_owned))
        .line_numbers(true)
        .highlight_active_line(true)
        .highlight_matching_brackets(false)
        .scroll_bar(true)
        .tab_width(tab_width)
        .height(s.editor_height.max(160.0))
        .spans(extra_spans)
        .on_edit(|s: &mut EditorAppState| &mut s.edit)
        .on_change(|s: &mut EditorAppState, _| {
            s.reset_transient_stacks(None);
            s.refresh_ast_cache();
        })
        .on_input_selection(|s: &mut EditorAppState, _| {
            s.refresh_ast_cache();
        })
        .build(k)
        .key(KEY_CODE_EDITOR);

    // 用圆角外框承载编辑器，并监听布局尺寸变化以自适应填充窗口高度
    col()
        .key("editor-frame")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .min_h(0.0)
        .radius(k.radius.md)
        .fill(k.c.layer_01)
        .on_layout(|s: &mut EditorAppState, rect| {
            if rect[3] > 60.0 && (s.editor_height - rect[3]).abs() > 1.0 {
                s.editor_height = rect[3];
            }
        })
        .child(editor)
}

// 构建右侧快捷键面板（分组展示、能力裁剪、点击执行、单键实时录制、冲突检测与恢复默认）
fn build_keymap_sidebar(s: &EditorAppState, k: &Kit, overlays: &mut Vec<El>) -> El {
    // 判断当前语言是否支持 AST（用于分组标题退化展示）
    let supports_ast = s.capabilities.contains(&LanguageFeature::Ast);

    // 面板顶部标题与批量操作按钮
    let header = row()
        .w_full()
        .center_y()
        .gap(6.0)
        .child(
            text("快捷键")
                .font(k.ty.ui_medium)
                .color(k.c.text_strong),
        )
        .child(el().grow(1.0))
        .child(
            Button::new("清空全部")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Mini)
                .on_press_tx(|s: &mut EditorAppState, tx: &mut Tx| {
                    s.recording_command = None;
                    s.keymap = crate::keymap::KeymapConfig::empty();
                    s.persist_keymap();
                    s.last_action = "已清空全部快捷键".to_owned();
                    s.edit.focused = true;
                    tx.focus(KEY_CODE_EDITOR, false);
                })
                .build(k),
        )
        .child(
            Button::new("恢复默认")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Mini)
                .on_press_tx(|s: &mut EditorAppState, tx: &mut Tx| {
                    s.recording_command = None;
                    s.keymap = crate::keymap::KeymapConfig::default_config();
                    s.persist_keymap();
                    s.last_action = "已恢复默认快捷键".to_owned();
                    s.edit.focused = true;
                    tx.focus(KEY_CODE_EDITOR, false);
                })
                .build(k),
        );

    // “跳转时同时选中”修饰键选择器
    let sel_mod_select = Select::new("sel-mod-select", SELECTION_MOD_OPTIONS)
        .appearance(SelectAppearance::Field)
        .width(106.0)
        .current(Some(format_selection_modifier(s.keymap.selection_modifier)))
        .open(s.sel_mod_select_open)
        .on_toggle(|s: &mut EditorAppState| {
            s.sel_mod_select_open = !s.sel_mod_select_open;
            s.lang_select_open = false;
            s.cancel_select_open = false;
        })
        .on_close(|s: &mut EditorAppState| {
            s.sel_mod_select_open = false;
        })
        .on_choose(|s: &mut EditorAppState, val: &str, tx: &mut Tx| {
            s.keymap.selection_modifier = parse_selection_modifier(val);
            s.persist_keymap();
            s.sel_mod_select_open = false;
            s.last_action = format!("跳转选中键: {val}");
            s.edit.focused = true;
            tx.focus(KEY_CODE_EDITOR, false);
        })
        .build(k, overlays);

    // “取消选区/多光标”预设选择器
    let cancel_label =
        current_cancel_preset_label(s.keymap.bindings.get(&CommandId::CollapseToSingleCursor));
    let cancel_select = Select::new("cancel-key-select", CANCEL_PRESET_LABELS)
        .appearance(SelectAppearance::Field)
        .width(106.0)
        .current(Some(cancel_label))
        .open(s.cancel_select_open)
        .on_toggle(|s: &mut EditorAppState| {
            s.cancel_select_open = !s.cancel_select_open;
            s.lang_select_open = false;
            s.sel_mod_select_open = false;
        })
        .on_close(|s: &mut EditorAppState| {
            s.cancel_select_open = false;
        })
        .on_choose(|s: &mut EditorAppState, val: &str, tx: &mut Tx| {
            if let Some(binding) = cancel_preset_binding(val) {
                s.keymap
                    .bindings
                    .insert(CommandId::CollapseToSingleCursor, binding);
            } else {
                s.keymap.bindings.remove(&CommandId::CollapseToSingleCursor);
            }
            s.persist_keymap();
            s.cancel_select_open = false;
            s.last_action = format!("取消键: {val}");
            s.edit.focused = true;
            tx.focus(KEY_CODE_EDITOR, false);
        })
        .build(k, overlays);

    // 滚动列表内部内容容器
    let mut list_col = col()
        .key("sidebar-list")
        .w_full()
        .gap(8.0)
        .child(
            row()
                .w_full()
                .center_y()
                .child(
                    text("跳转时同时选中")
                        .font(k.ty.small)
                        .color(k.c.text_base),
                )
                .child(el().grow(1.0))
                .child(sel_mod_select),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .child(
                    Button::new("取消选区/多光标")
                        .variant(ButtonVariant::Ghost)
                        .control_size(ControlSize::Mini)
                        .on_press_tx(|s: &mut EditorAppState, tx: &mut Tx| {
                            s.execute_command(
                                CommandId::CollapseToSingleCursor,
                                false,
                                true,
                                Some(tx),
                            );
                        })
                        .build(k)
                        .keyboard_focus_only(),
                )
                .child(el().grow(1.0))
                .child(cancel_select),
        );

    // 按固定顺序渲染经过当前语言能力裁剪后的所有命令分组
    for &group in COMMAND_GROUP_ORDER {
        let cmds: Vec<&CommandSpec> = s
            .specs
            .iter()
            .filter(|spec| spec.group == group && is_command_enabled(spec, &s.capabilities))
            .collect();
        if cmds.is_empty() {
            continue;
        }
        // 通用控制组中的 CollapseToSingleCursor 已在上方下拉框体现，避免重复一行
        let visible_cmds: Vec<&CommandSpec> = cmds
            .into_iter()
            .filter(|spec| spec.id != CommandId::CollapseToSingleCursor)
            .collect();
        if visible_cmds.is_empty() {
            continue;
        }

        list_col = list_col
            .child(Divider::horizontal().build(k))
            .child(
                text(group.label(supports_ast))
                    .font(k.ty.small_medium)
                    .color(k.c.text_muted),
            );
        for spec in visible_cmds {
            list_col = list_col.child(build_command_row(s, k, spec));
        }
    }

    // 放入可滚动视口并附加 kit 滚动条
    let scroll_vp = col()
        .key("sidebar-scroll")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(list_col);
    let scrolled = ScrollBar::scroll_bar_styled(scroll_vp, ScrollBarStyle::from_kit(k));

    // 右侧固定宽度卡片容器
    col()
        .key("keymap-sidebar")
        .w(340.0)
        .h_full()
        .padding(10.0)
        .gap(8.0)
        .radius(k.radius.md)
        .fill(k.c.layer_01)
        .border(1.0, k.c.border_weak)
        .child(header)
        .child(Divider::horizontal().build(k))
        .child(scrolled)
}

// 构建单条命令与右侧单键实时录制器行
fn build_command_row(s: &EditorAppState, k: &Kit, spec: &CommandSpec) -> El {
    // 获取当前语言下的显示标题、冲突列表与录制状态
    let cmd_id = spec.id;
    let title = display_command_title(spec, &s.capabilities);
    let binding = s.keymap.bindings.get(&cmd_id);
    let is_recording = s.recording_command == Some(cmd_id);
    let conflicts = find_conflicts(&s.keymap, &s.specs, &s.capabilities, cmd_id);

    // 左侧动作标题按钮：点击直接执行该命令并保持编辑器焦点
    let action_btn = Button::new(title)
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Mini)
        .on_press_tx(move |s: &mut EditorAppState, tx: &mut Tx| {
            s.execute_command(cmd_id, false, true, Some(tx));
        })
        .build(k)
        .keyboard_focus_only();

    // 行容器
    let mut row_el = row()
        .key(format!("cmd-row-{cmd_id:?}"))
        .w_full()
        .min_h(26.0)
        .gap(4.0)
        .center_y()
        .child(action_btn)
        .child(el().grow(1.0));

    // 存在冲突时显示警告徽章及冲突对象提示
    if !conflicts.is_empty() {
        let names: Vec<&str> = conflicts
            .iter()
            .filter_map(|cid| crate::keymap::find_spec(&s.specs, *cid))
            .map(|c| display_command_title(c, &s.capabilities))
            .collect();
        row_el = row_el.child(
            Badge::new("⚠")
                .variant(BadgeVariant::Accent)
                .build(k)
                .help(format!("与 {} 冲突", names.join("、"))),
        );
    }

    // 右侧快捷键录制触发器与清除按钮
    if is_recording {
        // 录制激活态：聚焦当前控件并通过 on_physical_input 实时捕获单次组合键
        let rec_key = format!("rec-btn-{cmd_id:?}");
        let rec_pill = row()
            .key(rec_key)
            .h(22.0)
            .px(8.0)
            .center()
            .radius(k.radius.sm)
            .fill(k.c.bg_base)
            .border(1.5, k.c.border_focus)
            .focusable(true)
            .on_press_tx(|s: &mut EditorAppState, tx: &mut Tx| {
                s.recording_command = None;
                s.edit.focused = true;
                tx.focus(KEY_CODE_EDITOR, false);
            })
            .on_physical_input(move |s: &mut EditorAppState, event, tx| {
                s.handle_record_physical(cmd_id, event, tx)
            })
            .child(
                text("请按键...")
                    .font(k.ty.small_medium)
                    .color(k.c.border_focus),
            );

        let clear_btn = Button::new("✕")
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Mini)
            .on_press_tx(move |s: &mut EditorAppState, tx: &mut Tx| {
                s.keymap.bindings.remove(&cmd_id);
                s.persist_keymap();
                s.recording_command = None;
                s.last_action = format!("已清除: {title}");
                s.edit.focused = true;
                tx.focus(KEY_CODE_EDITOR, false);
            })
            .build(k);

        row_el = row_el.child(rec_pill).child(clear_btn);
    } else {
        // 空闲展示态：渲染原生 Keybind 键帽组，点击立即切入录制态并请求焦点
        let rec_key = format!("rec-btn-{cmd_id:?}");
        let trigger_content = if let Some(b) = binding {
            Keybind::new(&binding_keycaps(b))
                .variant(KeybindVariant::Neutral)
                .build(k)
        } else {
            text("-").font(k.ty.small).color(k.c.text_faint)
        };
        let trigger_pill = row()
            .key(rec_key.clone())
            .h(22.0)
            .px(4.0)
            .center()
            .radius(k.radius.sm)
            .focusable(true)
            .on_press_tx(move |s: &mut EditorAppState, tx: &mut Tx| {
                s.recording_command = Some(cmd_id);
                s.last_action = format!("录制快捷键: {title}");
                tx.focus_when_shown(rec_key.clone(), true);
            })
            .child(trigger_content);

        row_el = row_el.child(trigger_pill);
    }

    row_el
}

// 构建文件大纲弹窗浮层（支持上下方向键、回车与鼠标点击跳转）
fn build_outline_dialog(s: &EditorAppState, k: &Kit, overlays: &mut Vec<El>) {
    // 生成大纲快捷键提示文本
    let shortcut_hint = s
        .keymap
        .bindings
        .get(&CommandId::ShowOutline)
        .map(format_binding_text)
        .unwrap_or_default();
    let title = if shortcut_hint.is_empty() {
        format!("大纲 · {}", s.language.file_name())
    } else {
        format!("大纲 · {} ({shortcut_hint})", s.language.file_name())
    };

    // 构建滚动条目列表
    let mut items_col = col().key(KEY_OUTLINE_DIALOG).w_full().gap(2.0).focusable(true);
    if s.outline_items.is_empty() {
        items_col = items_col.child(
            text("当前文档暂无大纲符号")
                .font(k.ty.small)
                .color(k.c.text_muted),
        );
    } else {
        for (idx, item) in s.outline_items.iter().enumerate() {
            let active = idx == s.outline_selected_index;
            let row_bg = if active {
                k.c.hover
            } else {
                Color::TRANSPARENT
            };
            let indent_px = (item.depth as f32) * 14.0;
            let entry = row()
                .key(format!("outline-item-{idx}"))
                .w_full()
                .h(28.0)
                .pl(8.0 + indent_px)
                .pr(8.0)
                .gap(8.0)
                .center_y()
                .radius(k.radius.sm)
                .fill(row_bg)
                .focusable(true)
                .on_press_tx(move |s: &mut EditorAppState, tx: &mut Tx| {
                    s.select_outline_index(idx, Some(tx));
                })
                .child(
                    Badge::new(item.kind.badge())
                        .variant(BadgeVariant::Accent)
                        .build(k),
                )
                .child(
                    text(item.name.clone())
                        .font(k.ty.ui_compact)
                        .color(k.c.text_base),
                )
                .child(el().grow(1.0))
                .child(
                    text(format!("Ln {}", item.line))
                        .font(k.ty.ui_compact)
                        .color(k.c.text_faint),
                );
            items_col = items_col.child(entry);
        }
    }

    // 放入固定高度滚动区域并以 Dialog 呈现
    let scroll_list = ScrollBar::scroll_bar_styled(
        col()
            .key("outline-scroll")
            .w_full()
            .h(276.0)
            .scroll(ScrollSpec { stick_bottom: false })
            .child(items_col),
        ScrollBarStyle::from_kit(k),
    );

    Dialog::new("outline-dialog", title)
        .open(true)
        .width(460.0)
        .on_close(|s: &mut EditorAppState| {
            s.close_overlay(None);
            s.edit.focused = true;
        })
        .child(col().w_full().px(14.0).pb(14.0).child(scroll_list))
        .build(k, overlays);
}
