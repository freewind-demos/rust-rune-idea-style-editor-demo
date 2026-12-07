// 声明类型定义模块
mod types;
// 声明快捷键规格、匹配与录制模块
mod keymap;
// 声明多语言 Tree-sitter 分析与格式化模块
mod language;
// 声明纯函数编辑演算、多光标、括号与搜索模块
mod editor_ops;
// 声明应用状态与命令执行模块
mod state;
// 声明 Rune / Rune-Kit 界面渲染模块
mod ui;

// 在非测试目标引入 Rune 窗口应用与规范构造器
use rune::{App, AppSpec};
// 引入应用状态与根视图构造器
use state::EditorAppState;
use ui::build_view;

// 构造完整的 Rune 桌面应用实例（同时供 main 启动和无头测试复用）
fn build_app() -> App<EditorAppState> {
    // 构造 1260x780 尺寸的应用规格，绑定状态工厂与视图树构建函数
    let spec = AppSpec::new(
        "IDEA Style Code Editor (Rune)",
        (1260.0, 780.0),
        EditorAppState::new,
        build_view,
    );
    // 注册窗口级物理快捷键捕获钩子并返回应用对象
    App::new(spec)
        .on_key_capture(|s: &mut EditorAppState, ev, tx| s.handle_window_key_capture(ev, tx))
}

// 程序主入口：启动 Rune 桌面事件循环
fn main() {
    // 启动窗口应用主循环
    build_app().run();
}

// 单元测试模块：校验核心编辑演算、AST 扩缩选区、大纲提取与能力裁剪行为
#[cfg(test)]
mod tests {
    // 引入状态与语言/键位模型用于回归验证
    use super::editor_ops::{
        cut_to_clipboard, delete_lines, duplicate_lines, extract_clipboard_text,
        find_enclosing_open_bracket, find_matching_bracket_offset, join_lines, move_lines,
        move_to_line_start, split_lines, toggle_line_comments, update_column_carets,
    };
    use super::keymap::{all_command_specs, find_conflicts, match_command, KeymapConfig};
    use super::language::{
        collect_ast_scopes, collect_non_code_ranges, extract_outline_items, format_document,
        parse_tree, sample_code,
    };
    use super::state::EditorAppState;
    use super::types::{CommandId, KeyModifier, LanguageId, SelectionRange};
    use rune::PhysicalKeyCode;

    // 验证 Smart Home 在首个非空白字符与第 0 列之间往返切换
    #[test]
    fn test_smart_home_toggle() {
        let text = "    const x = 1;";
        let first = move_to_line_start(text, &[SelectionRange::collapsed(10)], false);
        assert_eq!(first, vec![SelectionRange::collapsed(4)]);
        let second = move_to_line_start(text, &first, false);
        assert_eq!(second, vec![SelectionRange::collapsed(0)]);
    }

    // 验证可逆列扩展多光标以及跨短行时的列记忆锚点
    #[test]
    fn test_reversible_column_carets() {
        let text = "alpha_long\nbb\ncharlie_long";
        let (s1, a1) = update_column_carets(true, text, &[SelectionRange::collapsed(8)], None);
        assert_eq!(s1.len(), 2);
        assert_eq!(s1[1], SelectionRange::collapsed(13));
        let (s2, a2) = update_column_carets(true, text, &s1, Some(a1));
        assert_eq!(s2.len(), 3);
        assert_eq!(s2[2], SelectionRange::collapsed(22));
        // 反向向上收缩回 2 个光标后再回到第 1 个光标
        let (s3, _) = update_column_carets(false, text, &s2, Some(a2));
        assert_eq!(s3.len(), 2);
    }

    // 验证行删除、复制行、折行光标不变与合并行
    #[test]
    fn test_line_editing_commands() {
        let src = "  hello\n  world";
        let dup = duplicate_lines(src, &[SelectionRange::collapsed(4)]);
        assert_eq!(dup.text, "  hello\n  hello\n  world");

        let del = delete_lines(&dup.text, &[SelectionRange::collapsed(10)]);
        assert_eq!(del.text, src);

        let split = split_lines("  abcdef", &[SelectionRange::collapsed(5)]);
        assert_eq!(split.text, "  abc\n  def");
        assert_eq!(split.selections, vec![SelectionRange::collapsed(5)]);

        let joined = join_lines("  alpha\n  beta", &[SelectionRange::collapsed(2)]);
        assert_eq!(joined.text, "  alpha beta");
    }

    // 验证上下移动行与单行注释切换
    #[test]
    fn test_move_lines_and_comments() {
        let moved = move_lines(false, "one\ntwo\nthree", &[SelectionRange::collapsed(1)]);
        assert_eq!(moved.text, "two\none\nthree");

        let commented = toggle_line_comments("  let x = 1;", &[SelectionRange::collapsed(4)], Some("//"));
        assert_eq!(commented.text, "  // let x = 1;");
        let uncommented =
            toggle_line_comments(&commented.text, &commented.selections, Some("//"));
        assert_eq!(uncommented.text, "  let x = 1;");
    }

    // 验证多光标逐步选中匹配、回退历史栈及选中全部匹配
    #[test]
    fn test_occurrence_selection_and_undo_stack() {
        let mut state = EditorAppState::new();
        state.switch_language(LanguageId::PlainText, None);
        state.edit.replace_text("foo bar foo baz foo");
        state.edit.set_caret(1);
        state.execute_command(CommandId::SelectNextOccurrence, false, false, None);
        assert_eq!(state.current_selections(), vec![SelectionRange { anchor: 0, active: 3 }]);
        state.execute_command(CommandId::SelectNextOccurrence, false, false, None);
        assert_eq!(state.current_selections().len(), 2);
        state.execute_command(CommandId::UnselectOccurrence, false, false, None);
        assert_eq!(state.current_selections().len(), 1);
        state.execute_command(CommandId::SelectAllOccurrences, false, false, None);
        assert_eq!(state.current_selections().len(), 3);
    }

    // 验证 Tree-sitter 非代码区间屏蔽注释/字符串里的假括号，以及 AST 扩缩选区栈
    #[test]
    fn test_treesitter_ast_brackets_and_expand_shrink() {
        let src = sample_code(LanguageId::TypeScript);
        let tree = parse_tree(LanguageId::TypeScript, src).expect("ts tree");
        let non_code = collect_non_code_ranges(LanguageId::TypeScript, Some(&tree));
        assert!(!non_code.is_empty());

        // 定位到 `cleanTitle` 处验证 AST 作用域与扩缩选区
        let pos = src.find("cleanTitle").expect("cleanTitle");
        let scopes = collect_ast_scopes(Some(&tree), super::types::TextRange::new(pos, pos));
        assert!(!scopes.is_empty());

        let mut state = EditorAppState::new();
        state.edit.set_caret(pos);
        state.execute_command(CommandId::ExpandSelection, false, false, None);
        let expanded_word = state.primary_selection();
        assert_eq!(&src[expanded_word.ordered().start..expanded_word.ordered().end], "cleanTitle");
        state.execute_command(CommandId::ExpandSelection, false, false, None);
        assert!(state.primary_selection().ordered().len() > expanded_word.ordered().len());
        state.execute_command(CommandId::ShrinkSelection, false, false, None);
        assert_eq!(state.primary_selection(), expanded_word);

        // 验证光标位于开括号 `{` 之后（如 `export class OrderRenderer {|`）时不会选中半截行，而是优先选中 `{}` 内部再到 `{ ... }` 块
        let brace_sample = "export class OrderRenderer {\n  render(): void {\n    return;\n  }\n}\n";
        state.switch_language(LanguageId::TypeScript, None);
        state.edit.replace_text(brace_sample);
        let after_open_brace = brace_sample.find('{').unwrap() + 1;
        state.edit.set_caret(after_open_brace);
        state.execute_command(CommandId::ExpandSelection, false, false, None);
        let first_sel = state.primary_selection().ordered();
        assert_eq!(
            &brace_sample[first_sel.start..first_sel.end],
            "\n  render(): void {\n    return;\n  }\n"
        );
        state.execute_command(CommandId::ExpandSelection, false, false, None);
        let second_sel = state.primary_selection().ordered();
        assert_eq!(
            &brace_sample[second_sel.start..second_sel.end],
            "{\n  render(): void {\n    return;\n  }\n}"
        );
        state.execute_command(CommandId::ExpandSelection, false, false, None);
        let third_sel = state.primary_selection().ordered();
        assert!(brace_sample[third_sel.start..third_sel.end].starts_with("class OrderRenderer"));
        state.execute_command(CommandId::ExpandSelection, false, false, None);
        let fourth_sel = state.primary_selection().ordered();
        assert!(brace_sample[fourth_sel.start..fourth_sel.end].starts_with("export class OrderRenderer"));

        // 验证注释内假括号不干扰 Cmd+[ 外层括号跳转与 Cmd+] 配对跳转
        let inner = src.find("item.tags.length").expect("inner");
        let open_pos = find_enclosing_open_bracket(inner, src, &non_code).expect("open bracket");
        assert_eq!(&src[open_pos..open_pos + 1], "{");
        let close_pos = find_matching_bracket_offset(open_pos, src, &non_code).expect("close");
        assert_eq!(&src[close_pos..close_pos + 1], "}");
    }

    // 验证 Tree-sitter 大纲提取涵盖 TypeScript 与 Rust，且纯文本下能力自动裁剪
    #[test]
    fn test_outline_and_capability_pruning() {
        let ts_src = sample_code(LanguageId::TypeScript);
        let ts_tree = parse_tree(LanguageId::TypeScript, ts_src);
        let ts_outline = extract_outline_items(LanguageId::TypeScript, ts_tree.as_ref(), ts_src);
        assert!(ts_outline.iter().any(|i| i.name == "TaskItem"));
        assert!(ts_outline.iter().any(|i| i.name == "TaskFormatter"));
        assert!(ts_outline.iter().any(|i| i.name == "formatItem"));

        let rs_src = sample_code(LanguageId::Rust);
        let rs_tree = parse_tree(LanguageId::Rust, rs_src);
        let rs_outline = extract_outline_items(LanguageId::Rust, rs_tree.as_ref(), rs_src);
        assert!(rs_outline.iter().any(|i| i.name == "Summary"));
        assert!(rs_outline.iter().any(|i| i.name == "main"));

        // 能力裁剪校验：纯文本模式下 Cmd+/ 与 Cmd+F12 与 Alt+Cmd+L 不会被拦截
        let cfg = KeymapConfig::default_config();
        let specs = all_command_specs();
        let plain_caps = LanguageId::PlainText.capabilities();
        assert!(match_command(&cfg, &specs, &plain_caps, PhysicalKeyCode::Slash, &[KeyModifier::Meta]).is_none());
        assert!(match_command(&cfg, &specs, &plain_caps, PhysicalKeyCode::F12, &[KeyModifier::Meta]).is_none());
        assert!(match_command(
            &cfg,
            &specs,
            &plain_caps,
            PhysicalKeyCode::KeyL,
            &[KeyModifier::Alt, KeyModifier::Meta]
        )
        .is_none());

        // 精确匹配优先于剥离 Shift：Shift+Cmd+[ 应命中 JumpToInnerBracket 而非扩选跳外括号
        let ts_caps = LanguageId::TypeScript.capabilities();
        let matched = match_command(
            &cfg,
            &specs,
            &ts_caps,
            PhysicalKeyCode::BracketLeft,
            &[KeyModifier::Shift, KeyModifier::Meta],
        )
        .expect("shift+cmd+[");
        assert_eq!(matched.command_id, CommandId::JumpToInnerBracket);
        assert!(!matched.extend_selection);
    }

    // 验证代码格式化与键位冲突检测
    #[test]
    fn test_format_and_conflict_detection() {
        let messy = "fn main() {\nprintln!(\"hi\");\n}";
        let res = format_document(LanguageId::Rust, messy, &[SelectionRange::collapsed(12)]);
        assert_eq!(res.text, "fn main() {\n    println!(\"hi\");\n}");

        let mut cfg = KeymapConfig::default_config();
        let specs = all_command_specs();
        let caps = LanguageId::TypeScript.capabilities();
        assert!(find_conflicts(&cfg, &specs, &caps, CommandId::DeleteLine).is_empty());
        // 人为制造 Cmd+Y 与 Cmd+D 冲突
        let dup_binding = cfg.bindings.get(&CommandId::DuplicateLine).cloned().unwrap();
        cfg.bindings.insert(CommandId::DeleteLine, dup_binding);
        assert_eq!(
            find_conflicts(&cfg, &specs, &caps, CommandId::DeleteLine),
            vec![CommandId::DuplicateLine]
        );
    }

    // 验证 Rune 无头运行时：完整视图渲染、全局快捷键拦截、大纲弹窗与单键实时录制
    #[test]
    fn test_headless_runtime_key_capture_and_overlays() {
        use rune::{Env, Key, KeyEvent, Mods, PhysicalInput};
        // 创建与桌面一致的 1260x780 无头运行时（测试期间关闭磁盘写入以免污染仓库 keymap.json）
        let mut rt = super::build_app().headless_runtime((1260.0, 780.0), Env::new(true, 1.0));
        rt.update(|s, _| s.persist_to_repo = false);
        rt.frame(0.0);

        // 确认主界面与 CodeEditor、右侧面板元素均已成功挂载
        assert!(rt.find("top-bar").is_some());
        assert!(rt.find("idea-code-editor").is_some());
        assert!(rt.find("keymap-sidebar").is_some());

        // 通过物理键码模拟 Cmd+D 复制首行，验证编辑器文本真实更新与撤销栈保留
        let meta_mods = Mods {
            cmd: true,
            logo: true,
            ..Mods::default()
        };
        let initial_lines = rt.state.total_lines();
        rt.key_with(
            KeyEvent {
                key: Key::Command('d'),
                mods: meta_mods,
            },
            PhysicalKeyCode::KeyD,
            Some('d'),
        );
        rt.frame(0.0);
        assert_eq!(rt.state.total_lines(), initial_lines + 1);

        // 验证 Cmd+Z 可撤销刚才由 undo_group 提交的复制行
        rt.key_with(
            KeyEvent {
                key: Key::Command('z'),
                mods: meta_mods,
            },
            PhysicalKeyCode::KeyZ,
            Some('z'),
        );
        rt.frame(0.0);
        assert_eq!(rt.state.total_lines(), initial_lines);

        // 验证 Cmd+F12 打开大纲弹窗，Escape 关闭大纲弹窗
        rt.key_with(
            KeyEvent {
                key: Key::Function(12),
                mods: meta_mods,
            },
            PhysicalKeyCode::F12,
            None,
        );
        rt.frame(0.0);
        assert_eq!(rt.state.active_overlay, super::types::ActiveOverlay::Outline);
        assert!(rt.find("idea-outline-dialog").is_some());

        rt.key_with(KeyEvent::from(Key::Escape), PhysicalKeyCode::Escape, None);
        rt.frame(0.0);
        assert_eq!(rt.state.active_overlay, super::types::ActiveOverlay::None);

        // 验证点击右侧快捷键徽章进入录制态并通过物理输入重新绑定快捷键
        let (rx, ry) = rt.find("rec-btn-DeleteLine").expect("delete line keybind");
        rt.pointer_down(rx, ry);
        rt.pointer_up(rx, ry);
        rt.frame(0.0);
        assert_eq!(rt.state.recording_command, Some(CommandId::DeleteLine));

        // 模拟按下 Alt+K 录制新绑定
        let alt_mods = Mods {
            alt: true,
            ..Mods::default()
        };
        rt.physical_key_input(
            PhysicalInput::Key {
                key: PhysicalKeyCode::KeyK,
                mods: alt_mods,
                pressed: true,
                repeat: false,
                text: None,
                consumed_mods: Mods::default(),
            },
            KeyEvent {
                key: Key::Text("˚".into()),
                mods: alt_mods,
            },
            Some('k'),
        );
        rt.frame(0.0);
        assert_eq!(rt.state.recording_command, None);
        assert_eq!(
            rt.state.keymap.bindings.get(&CommandId::DeleteLine).map(|b| b.code),
            Some(PhysicalKeyCode::KeyK)
        );
    }

    // 验证仓库根目录 keymap.json 路径解析与 JSON 读写持久化往返
    #[test]
    fn test_repo_keymap_json_persistence() {
        let repo_path = super::keymap::repo_keymap_path();
        assert!(repo_path.ends_with("keymap.json"));
        assert!(repo_path.parent().is_some_and(|dir| dir.join("Cargo.toml").is_file()));

        let mut cfg = KeymapConfig::default_config();
        cfg.selection_modifier = Some(KeyModifier::Alt);
        if let Some(b) = cfg.bindings.get_mut(&CommandId::DeleteLine) {
            b.code = PhysicalKeyCode::KeyK;
            b.key_label = "K";
            b.modifiers = vec![KeyModifier::Alt];
        }

        let temp_file = std::env::temp_dir().join("rust-rune-idea-editor-keymap-test.json");
        cfg.save_to_path(&temp_file);
        let reloaded = KeymapConfig::load_from_path(&temp_file);
        let _ = std::fs::remove_file(&temp_file);

        assert_eq!(reloaded.selection_modifier, Some(KeyModifier::Alt));
        assert_eq!(
            reloaded.bindings.get(&CommandId::DeleteLine).map(|b| b.code),
            Some(PhysicalKeyCode::KeyK)
        );
    }

    // 无选区复制光标所在整行，内容带末尾换行且文本与光标不变
    #[test]
    fn test_copy_line_without_selection() {
        let text = "alpha\nbeta\ngamma";
        let sels = vec![SelectionRange::collapsed(8)];
        assert_eq!(extract_clipboard_text(text, &sels), "beta\n");
        assert_eq!(text, "alpha\nbeta\ngamma");
    }

    // 多光标落在同一行只复制一次
    #[test]
    fn test_copy_same_line_deduplicated() {
        let text = "alpha\nbeta";
        let sels = vec![SelectionRange::collapsed(1), SelectionRange::collapsed(3)];
        assert_eq!(extract_clipboard_text(text, &sels), "alpha\n");
    }

    // 跨行多光标按行号升序复制，每行各带末尾换行
    #[test]
    fn test_copy_cross_lines_sorted() {
        let text = "alpha\nbeta\ngamma";
        let sels = vec![SelectionRange::collapsed(8), SelectionRange::collapsed(1)];
        assert_eq!(extract_clipboard_text(text, &sels), "alpha\nbeta\n");
    }

    // 空文档复制得到空串
    #[test]
    fn test_copy_empty_document() {
        assert_eq!(extract_clipboard_text("", &[SelectionRange::collapsed(0)]), "");
    }

    // 有非空选区时按选区顺序以换行拼接，折叠光标不参与
    #[test]
    fn test_copy_non_empty_selections() {
        let text = "alpha\nbeta";
        let sels = vec![
            SelectionRange { anchor: 0, active: 5 },
            SelectionRange { anchor: 6, active: 10 },
        ];
        assert_eq!(extract_clipboard_text(text, &sels), "alpha\nbeta");
    }

    // 无选区剪切：剪贴板为整行，文本删除该行且尽量保持列
    #[test]
    fn test_cut_line_without_selection() {
        let text = "alpha\nbeta\ngamma";
        let sels = vec![SelectionRange::collapsed(8)];
        let (clip, res) = cut_to_clipboard(text, &sels);
        assert_eq!(clip, "beta\n");
        assert_eq!(res.text, "alpha\ngamma");
        assert_eq!(res.selections[0].active, 8);
    }

    // 有选区剪切只删非空区间，折叠光标不额外退格
    #[test]
    fn test_cut_selection_keeps_collapsed_caret() {
        let text = "abcdef";
        let sels = vec![
            SelectionRange { anchor: 0, active: 2 },
            SelectionRange::collapsed(4),
        ];
        let (clip, res) = cut_to_clipboard(text, &sels);
        assert_eq!(clip, "ab");
        assert_eq!(res.text, "cdef");
        assert_eq!(res.selections.len(), 2);
        assert_eq!(res.selections[0].active, 0);
        assert_eq!(res.selections[1].active, 2);
    }
}
