// 引入树语法结构与时间/集合标准库类型
use std::collections::HashSet;
// 引入 Rune 的文本编辑模型、多光标类型、按键事件与物理键码
use rune::{Caret, Key, KeyEvent, PhysicalInput, PhysicalKeyCode, TextEdit, Tx};
// 引入 Tree-sitter 语法树类型用于增量/缓存解析
use tree_sitter::Tree;

// 引入纯编辑演算函数集合
use crate::editor_ops::{
    clamp_char_boundary, compute_expanded_selection, compute_line_bounds,
    current_occurrence_ranges, cut_to_clipboard, delete_lines, duplicate_lines,
    extract_clipboard_text, find_enclosing_open_bracket,
    find_matching_bracket_offset, find_matching_bracket_pair, goto_line_col, insert_line_above,
    insert_line_below, join_lines, line_and_column, move_lines, move_to_file_end,
    move_to_file_start, move_to_line_end, move_to_line_start, move_word_left, move_word_right,
    normalize_selections, replace_all_matches, replace_single_match, search_ranges,
    select_all_occurrences, select_next_occurrence, split_lines, toggle_line_comments,
    update_column_carets,
};
// 引入快捷键声明表、匹配与录制转换工具
use crate::keymap::{
    all_command_specs, binding_from_physical, display_command_title, find_spec,
    is_command_enabled, match_command, KeymapConfig,
};
// 引入 Tree-sitter 多语言分析、格式化与示例文本模块
use crate::language::{
    collect_ast_scopes, collect_non_code_ranges, current_node_type, extract_outline_items,
    format_document, parse_tree, sample_code,
};
// 引入核心数据类型
use crate::types::{
    ActiveOverlay, ColumnCaretAnchor, CommandId, CommandSpec, LanguageFeature, LanguageId,
    OutlineItem, SelectionRange, TextEditResult, TextRange,
};

// 编辑器主元素与浮层输入框的稳定焦点键名常量
pub const KEY_CODE_EDITOR: &str = "idea-code-editor";
// 查找输入框的焦点键名
pub const KEY_SEARCH_INPUT: &str = "idea-search-input";
// 替换输入框的焦点键名
pub const KEY_REPLACE_INPUT: &str = "idea-replace-input";
// 跳转到行输入框的焦点键名
pub const KEY_GOTO_INPUT: &str = "idea-goto-input";
// 大纲弹窗列表的焦点键名
pub const KEY_OUTLINE_DIALOG: &str = "idea-outline-dialog";

// 编辑器应用完整状态结构
pub struct EditorAppState {
    // 静态 33 条命令规格表缓存
    pub specs: Vec<CommandSpec>,
    // 当前选中的示例语言
    pub language: LanguageId,
    // 当前语言启用的能力集合缓存
    pub capabilities: HashSet<LanguageFeature>,
    // 由 Rune 原生管理的多光标 TextEdit 文档缓冲
    pub edit: TextEdit,
    // 针对当前 edit.text 缓存的 Tree-sitter 语法树
    pub cached_tree: Option<Tree>,
    // 生成 cached_tree 时对应的语言标识
    pub cached_tree_lang: LanguageId,
    // 生成 cached_tree 时对应的文本内容快照，避免每帧重复解析
    pub cached_tree_text: String,
    // 缓存当前文本提取的大纲条目
    pub outline_items: Vec<OutlineItem>,
    // 缓存当前文本提取的非代码区间（注释/字符串）
    pub non_code_ranges: Vec<TextRange>,
    // 当前快捷键映射与跳转选中修饰键配置
    pub keymap: KeymapConfig,
    // 正在录制新快捷键的命令 ID（非空时等待物理按键）
    pub recording_command: Option<CommandId>,
    // 顶部状态栏展示的最近一次触发动作名称
    pub last_action: String,
    // 界面语言下拉菜单是否展开
    pub lang_select_open: bool,
    // 跳转选中修饰键下拉菜单是否展开
    pub sel_mod_select_open: bool,
    // 取消键预设下拉菜单是否展开
    pub cancel_select_open: bool,
    // 当前开启的浮层上下文（无/查找/替换/跳行/大纲）
    pub active_overlay: ActiveOverlay,
    // 查找栏内嵌文本编辑状态
    pub search_edit: TextEdit,
    // 替换栏内嵌文本编辑状态
    pub replace_edit: TextEdit,
    // 跳转到行输入条内嵌文本编辑状态
    pub goto_edit: TextEdit,
    // 当前高亮选中的查找匹配下标
    pub active_search_index: Option<usize>,
    // 大纲浮层中当前键盘选中的条目下标
    pub outline_selected_index: usize,
    // 可逆列光标扩展记忆锚点
    pub column_caret_anchor: Option<ColumnCaretAnchor>,
    // AST 扩大选区历史栈（供 Shift+Cmd+E 逐步回退）
    pub selection_history: Vec<SelectionRange>,
    // 括号跳出历史栈（供 Shift+Cmd+[ 逐步内收）
    pub bracket_history: Vec<SelectionRange>,
    // 选中下一个匹配历史栈（供 Ctrl+Shift+G 逐步回退）
    pub occurrence_history: Vec<Vec<SelectionRange>>,
    // 主题暗色/亮色开关（默认开启暗色 IDEA 风格）
    pub dark_mode: bool,
    // 编辑器外框实测高度（随窗口缩放与上方搜索栏显隐自适应）
    pub editor_height: f32,
    // 是否把快捷键修改自动持久化到仓库根目录 keymap.json
    pub persist_to_repo: bool,
}

impl EditorAppState {
    // 创建应用启动初始状态：默认加载 TypeScript 示例并初始化 Tree-sitter 解析缓存
    pub fn new() -> Self {
        // 默认语言设为 TypeScript
        let language = LanguageId::TypeScript;
        // 取出 TypeScript 开箱示例代码
        let initial_text = sample_code(language);
        // 初始化支持代码行首尾模式的 TextEdit，并将光标置于第 0 字节
        let mut edit = TextEdit::new(initial_text).with_line_home_end(true);
        edit.set_caret(0);
        edit.focused = true;

        // 构造初始状态结构体
        let mut state = Self {
            specs: all_command_specs(),
            language,
            capabilities: language.capabilities(),
            edit,
            cached_tree: None,
            cached_tree_lang: language,
            cached_tree_text: String::new(),
            outline_items: Vec::new(),
            non_code_ranges: Vec::new(),
            keymap: KeymapConfig::load_from_repo(),
            recording_command: None,
            last_action: "就绪".to_owned(),
            lang_select_open: false,
            sel_mod_select_open: false,
            cancel_select_open: false,
            active_overlay: ActiveOverlay::None,
            search_edit: TextEdit::new(""),
            replace_edit: TextEdit::new(""),
            goto_edit: TextEdit::new(""),
            active_search_index: None,
            outline_selected_index: 0,
            column_caret_anchor: None,
            selection_history: Vec::new(),
            bracket_history: Vec::new(),
            occurrence_history: Vec::new(),
            dark_mode: true,
            editor_height: 700.0,
            persist_to_repo: true,
        };
        // 立即同步首帧语法树、大纲与非代码区间缓存
        state.refresh_ast_cache();
        state
    }

    // 在启用仓库持久化时将快捷键配置保存到仓库根目录 keymap.json
    pub fn persist_keymap(&self) {
        // 仅在持久化开关打开时写入磁盘，避免单元测试污染仓库工作树
        if self.persist_to_repo {
            self.keymap.save_to_repo();
        }
    }

    // 同步更新 Tree-sitter 语法树、大纲列表与非代码区间缓存（仅在语言或文本变化时重算）
    pub fn refresh_ast_cache(&mut self) {
        // 若语言和文本均未变化且已有对应缓存，则跳过重复解析
        if self.cached_tree_lang == self.language && self.cached_tree_text == self.edit.text {
            return;
        }
        // 更新缓存键快照
        self.cached_tree_lang = self.language;
        self.cached_tree_text = self.edit.text.clone();
        // 调用 Tree-sitter 解析完整源码
        self.cached_tree = parse_tree(self.language, &self.edit.text);
        // 更新非代码区间（注释/字符串）缓存
        self.non_code_ranges = collect_non_code_ranges(self.language, self.cached_tree.as_ref());
        // 更新大纲符号列表缓存
        self.outline_items =
            extract_outline_items(self.language, self.cached_tree.as_ref(), &self.edit.text);
    }

    // 读取 Rune TextEdit 中所有光标/选区并转为有序文档顺序的 SelectionRange 集合
    pub fn current_selections(&self) -> Vec<SelectionRange> {
        // 从 TextEdit 提取主光标与次光标集合
        let raw: Vec<SelectionRange> = self
            .edit
            .carets()
            .into_iter()
            .map(|c| SelectionRange {
                anchor: c.anchor,
                active: c.focus,
            })
            .collect();
        // 统一归一化排序确保 selections[0] 处于规范基准
        normalize_selections(&raw, &self.edit.text)
    }

    // 读取主光标选区（TextEdit 自身持有的 anchor/focus）
    pub fn primary_selection(&self) -> SelectionRange {
        // 钳制到字符边界并构造选区
        SelectionRange {
            anchor: clamp_char_boundary(&self.edit.text, self.edit.anchor),
            active: clamp_char_boundary(&self.edit.text, self.edit.focus),
        }
    }

    // 将新的多光标选区列表写回 Rune TextEdit
    fn apply_selections(&mut self, selections: &[SelectionRange]) {
        // 归一化后拆分出主光标和次光标写入 TextEdit
        let norm = normalize_selections(selections, &self.edit.text);
        let primary = norm
            .first()
            .copied()
            .unwrap_or_else(|| SelectionRange::collapsed(0));
        let secondary: Vec<Caret> = norm
            .iter()
            .skip(1)
            .map(|s| Caret::selection(s.anchor, s.active))
            .collect();
        self.edit
            .set_carets(Caret::selection(primary.anchor, primary.active), secondary);
    }

    // 将纯函数编辑结果通过单一 undo_group 写入 TextEdit，保留原厂 Cmd+Z 撤销栈
    fn commit_text_edit(&mut self, res: TextEditResult, action_title: &str) {
        // 文本确实发生变化时才走 undo_group 替换全文，否则只同步光标
        if res.text != self.edit.text {
            let norm = normalize_selections(&res.selections, &res.text);
            let primary = norm
                .first()
                .copied()
                .unwrap_or_else(|| SelectionRange::collapsed(0));
            let secondary: Vec<Caret> = norm
                .iter()
                .skip(1)
                .map(|s| Caret::selection(s.anchor, s.active))
                .collect();
            let next_text = res.text;
            self.edit.undo_group(|e| {
                e.set_selection(0, e.text.len());
                e.insert(&next_text);
                e.set_carets(Caret::selection(primary.anchor, primary.active), secondary);
            });
            self.refresh_ast_cache();
        } else {
            self.apply_selections(&res.selections);
        }
        // 文本编辑会重置全部临时可逆导航栈
        self.reset_transient_stacks(None);
        self.last_action = action_title.to_owned();
    }

    // 清理临时可逆导航栈（按需保留指定类别的导航栈）
    pub fn reset_transient_stacks(&mut self, keep: Option<&str>) {
        // 按传入标识选择性清空四种可逆状态
        if keep != Some("column") {
            self.column_caret_anchor = None;
        }
        if keep != Some("selection") {
            self.selection_history.clear();
        }
        if keep != Some("bracket") {
            self.bracket_history.clear();
        }
        if keep != Some("occurrence") {
            self.occurrence_history.clear();
        }
    }

    // 切换当前展示语言，重置示例文本与分析缓存
    pub fn switch_language(&mut self, lang: LanguageId, tx: Option<&mut Tx>) {
        // 更新语言与启用能力集
        self.language = lang;
        self.capabilities = lang.capabilities();
        self.lang_select_open = false;
        self.recording_command = None;
        self.active_overlay = ActiveOverlay::None;
        // 替换缓冲区为对应语言示例文本
        self.edit.replace_text(sample_code(lang));
        self.edit.set_caret(0);
        self.edit.focused = true;
        self.reset_transient_stacks(None);
        self.refresh_ast_cache();
        self.last_action = format!("切换语言: {}", lang.label());
        // 若有事务上下文则把焦点送回代码编辑器
        if let Some(tx) = tx {
            tx.focus(KEY_CODE_EDITOR, false);
        }
    }

    // 重置当前语言示例文本与光标
    pub fn reset_sample(&mut self, tx: Option<&mut Tx>) {
        // 用初始示例覆盖编辑内容
        self.edit.replace_text(sample_code(self.language));
        self.edit.set_caret(0);
        self.edit.focused = true;
        self.reset_transient_stacks(None);
        self.active_overlay = ActiveOverlay::None;
        self.refresh_ast_cache();
        self.last_action = "重置示例".to_owned();
        if let Some(tx) = tx {
            tx.focus(KEY_CODE_EDITOR, false);
        }
    }

    // 返回主光标所在 1-based 行号与列号
    pub fn primary_line_col_1based(&self) -> (usize, usize) {
        // 转换主光标活动端字节偏移为 0-based 行列再加 1
        let primary = self.primary_selection();
        let (line, col) = line_and_column(primary.active, &self.edit.text);
        (line + 1, col + 1)
    }

    // 返回当前总行数
    pub fn total_lines(&self) -> usize {
        // 统计行边界长度
        compute_line_bounds(&self.edit.text).len()
    }

    // 返回当前光标所在 AST 节点类型或纯文本区间类型
    pub fn current_ast_node_label(&self) -> String {
        // 调用语言模块计算节点名
        current_node_type(
            self.language,
            self.cached_tree.as_ref(),
            self.primary_selection(),
            &self.edit.text,
        )
    }

    // 返回当前与光标相邻的配对括号范围，供高亮渲染使用
    pub fn active_bracket_pair(&self) -> Option<(usize, usize)> {
        // 基于 Tree-sitter 非代码区间跳过注释和字符串内的假括号
        find_matching_bracket_pair(
            self.primary_selection().active,
            &self.edit.text,
            &self.non_code_ranges,
        )
    }

    // 返回当前光标所在词的全篇同词高亮范围
    pub fn active_occurrence_ranges(&self) -> Vec<TextRange> {
        // 仅在存在多个相同词时高亮，避免单次出现干扰阅读
        current_occurrence_ranges(self.primary_selection(), &self.edit.text)
    }

    // 返回当前搜索匹配区间列表
    pub fn search_matches(&self) -> Vec<TextRange> {
        // 仅在查找或替换条打开且关键词非空时执行全文检索
        if matches!(
            self.active_overlay,
            ActiveOverlay::Find | ActiveOverlay::Replace
        ) && !self.search_edit.text.is_empty()
        {
            search_ranges(&self.search_edit.text, &self.edit.text)
        } else {
            Vec::new()
        }
    }

    // 打开查找或替换栏，若有单行选区则自动填入查找框
    pub fn open_search_bar(&mut self, replace_mode: bool, tx: Option<&mut Tx>) {
        // 若主选区是单行非空文本，将其同步到查找输入框
        let ordered = self.primary_selection().ordered();
        if !ordered.is_empty() {
            let selected = &self.edit.text[ordered.start..ordered.end];
            if !selected.contains('\n') {
                self.search_edit.replace_text(selected);
            }
        }
        // 更新当前浮层模式并刷新首个匹配索引
        self.active_overlay = if replace_mode {
            ActiveOverlay::Replace
        } else {
            ActiveOverlay::Find
        };
        let matches = self.search_matches();
        self.active_search_index = (!matches.is_empty()).then_some(0);
        self.last_action = if replace_mode {
            "打开替换".to_owned()
        } else {
            "打开查找".to_owned()
        };
        // 将焦点移入查找框并全选关键字
        self.search_edit
            .set_selection(0, self.search_edit.text.len());
        if let Some(tx) = tx {
            tx.focus_when_shown(KEY_SEARCH_INPUT, false);
        }
    }

    // 更新查找关键词并自动选中首个匹配
    pub fn on_search_query_changed(&mut self) {
        // 重算匹配集合
        let matches = self.search_matches();
        if let Some(first) = matches.first().copied() {
            self.active_search_index = Some(0);
            self.reset_transient_stacks(None);
            self.apply_selections(&[SelectionRange {
                anchor: first.start,
                active: first.end,
            }]);
        } else {
            self.active_search_index = None;
        }
    }

    // 跳转到上一条或下一条查找匹配
    pub fn step_search_match(&mut self, forward: bool) {
        // 取当前所有匹配项，空集则不操作
        let matches = self.search_matches();
        if matches.is_empty() {
            self.active_search_index = None;
            return;
        }
        let next_idx = match (self.active_search_index, forward) {
            (Some(idx), true) => (idx + 1) % matches.len(),
            (Some(idx), false) => (idx + matches.len() - 1) % matches.len(),
            (None, true) => 0,
            (None, false) => matches.len() - 1,
        };
        // 高亮并选中目标匹配区间
        let target = matches[next_idx];
        self.active_search_index = Some(next_idx);
        self.reset_transient_stacks(None);
        self.apply_selections(&[SelectionRange {
            anchor: target.start,
            active: target.end,
        }]);
        self.last_action = format!("查找 {}/{}", next_idx + 1, matches.len());
    }

    // 替换当前高亮命中的搜索结果并跳到下一个匹配
    pub fn replace_current_match(&mut self) {
        // 获取当前匹配数组与索引
        let matches = self.search_matches();
        if matches.is_empty() {
            return;
        }
        let idx = self
            .active_search_index
            .unwrap_or(0)
            .min(matches.len().saturating_sub(1));
        let target = matches[idx];
        let replacement = self.replace_edit.text.clone();
        // 执行单处替换并同步 undo_group
        let res = replace_single_match(&self.edit.text, target, &replacement);
        self.commit_text_edit(res, "替换当前匹配");
        // 重新计算剩余匹配并高亮下一个条目
        let next_matches = self.search_matches();
        if !next_matches.is_empty() {
            let next_idx = idx % next_matches.len();
            self.active_search_index = Some(next_idx);
            let m = next_matches[next_idx];
            self.apply_selections(&[SelectionRange {
                anchor: m.start,
                active: m.end,
            }]);
        } else {
            self.active_search_index = None;
        }
    }

    // 替换全文中所有查找匹配
    pub fn replace_all(&mut self) {
        // 检索关键词非空时执行全文替换
        let query = self.search_edit.text.clone();
        if query.is_empty() {
            return;
        }
        let replacement = self.replace_edit.text.clone();
        let (res, count) = replace_all_matches(&self.edit.text, &query, &replacement);
        if count > 0 {
            self.commit_text_edit(res, &format!("全部替换 ({count} 处)"));
            self.active_search_index = None;
        }
    }

    // 打开跳转到指定行输入条并预填当前 "行:列"
    pub fn open_goto_line(&mut self, tx: Option<&mut Tx>) {
        // 预填当前主光标的 1-based 行列
        let (line, col) = self.primary_line_col_1based();
        self.goto_edit.replace_text(format!("{line}:{col}"));
        self.goto_edit.set_selection(0, self.goto_edit.text.len());
        self.active_overlay = ActiveOverlay::GotoLine;
        self.last_action = "跳转到指定行".to_owned();
        if let Some(tx) = tx {
            tx.focus_when_shown(KEY_GOTO_INPUT, false);
        }
    }

    // 解析 "行" 或 "行:列" 输入并执行跳转，然后关闭输入条把焦点归还编辑器
    pub fn submit_goto_line(&mut self, tx: Option<&mut Tx>) {
        // 清理输入字符串并按冒号切分行列
        let raw = self.goto_edit.text.trim();
        let mut parts = raw.split(':');
        let Some(line_str) = parts.next() else {
            return;
        };
        let Ok(line_num) = line_str.trim().parse::<usize>() else {
            return;
        };
        let col_num = match parts.next() {
            Some(c) if parts.next().is_none() => match c.trim().parse::<usize>() {
                Ok(v) => Some(v.max(1)),
                Err(_) => return,
            },
            None => None,
            Some(_) => return,
        };
        // 执行行首/指定列跳转并还原焦点
        let next_sels = goto_line_col(&self.edit.text, line_num.max(1), col_num);
        self.reset_transient_stacks(None);
        self.apply_selections(&next_sels);
        self.active_overlay = ActiveOverlay::None;
        self.last_action = format!("跳转到第 {} 行", line_num.max(1));
        if let Some(tx) = tx {
            tx.focus(KEY_CODE_EDITOR, false);
        }
    }

    // 切换文件大纲浮层弹窗，并自动对齐最接近当前光标的符号项
    pub fn toggle_outline(&mut self, tx: Option<&mut Tx>) {
        // 若当前语言不支持大纲则直接忽略
        if !self.capabilities.contains(&LanguageFeature::Outline) {
            return;
        }
        // 已打开则关闭并交还编辑器焦点
        if self.active_overlay == ActiveOverlay::Outline {
            self.active_overlay = ActiveOverlay::None;
            self.last_action = "关闭大纲".to_owned();
            if let Some(tx) = tx {
                tx.focus(KEY_CODE_EDITOR, false);
            }
            return;
        }
        // 确保最新 AST 大纲已生成并定位默认高亮条目
        self.refresh_ast_cache();
        let cursor = self.primary_selection().active;
        let best = self
            .outline_items
            .iter()
            .rposition(|item| item.offset <= cursor)
            .unwrap_or(0);
        self.outline_selected_index = best;
        self.active_overlay = ActiveOverlay::Outline;
        self.last_action = "显示大纲".to_owned();
        if let Some(tx) = tx {
            tx.focus_when_shown(KEY_OUTLINE_DIALOG, false);
        }
    }

    // 从大纲列表中选中指定下标条目并跳转光标
    pub fn select_outline_index(&mut self, idx: usize, tx: Option<&mut Tx>) {
        // 校验下标有效性后跳转并关闭浮层
        if let Some(item) = self.outline_items.get(idx).cloned() {
            self.reset_transient_stacks(None);
            self.apply_selections(&[SelectionRange::collapsed(item.offset)]);
            self.active_overlay = ActiveOverlay::None;
            self.last_action = format!("跳转大纲: {}", item.name);
            if let Some(tx) = tx {
                tx.focus(KEY_CODE_EDITOR, false);
            }
        }
    }

    // 关闭当前任何已激活浮层并将焦点还给编辑器
    pub fn close_overlay(&mut self, tx: Option<&mut Tx>) {
        // 仅在浮层开启时执行关闭
        if self.active_overlay != ActiveOverlay::None {
            self.active_overlay = ActiveOverlay::None;
            self.last_action = "关闭浮层".to_owned();
            if let Some(tx) = tx {
                tx.focus(KEY_CODE_EDITOR, false);
            }
        }
    }

    // 执行指定命令（既可由物理快捷键触发，也可由右侧面板点击直接触发）
    pub fn execute_command(
        &mut self,
        command_id: CommandId,
        extend_selection: bool,
        from_sidebar: bool,
        mut tx: Option<&mut Tx>,
    ) {
        // 查找命令静态规格并按当前语言能力裁剪
        let Some(spec) = find_spec(&self.specs, command_id).cloned() else {
            return;
        };
        if !is_command_enabled(&spec, &self.capabilities) {
            return;
        }

        // 确保 AST 缓存与当前缓冲区同步
        self.refresh_ast_cache();
        let title = display_command_title(&spec, &self.capabilities);
        let norm = self.current_selections();
        let primary = self.primary_selection();

        // 根据命令枚举分发执行对应状态迁移
        match command_id {
            CommandId::OpenFind => {
                self.open_search_bar(false, tx.as_deref_mut());
                return;
            }
            CommandId::OpenReplace => {
                self.open_search_bar(true, tx.as_deref_mut());
                return;
            }
            CommandId::GotoLine => {
                self.open_goto_line(tx.as_deref_mut());
                return;
            }
            CommandId::ShowOutline => {
                self.toggle_outline(tx.as_deref_mut());
                return;
            }
            CommandId::CollapseToSingleCursor => {
                // 当有浮层激活时 Esc 优先关闭浮层
                if self.active_overlay != ActiveOverlay::None {
                    self.close_overlay(tx.as_deref_mut());
                    return;
                }
                // 否则折叠多光标与非空选区
                let has_sel = norm.iter().any(|s| !s.is_collapsed());
                if norm.len() > 1 || has_sel {
                    self.reset_transient_stacks(None);
                    self.apply_selections(&[SelectionRange::collapsed(primary.active)]);
                    self.last_action = title.to_owned();
                }
            }
            CommandId::MoveToLineStart => {
                let next = move_to_line_start(&self.edit.text, &norm, extend_selection);
                self.reset_transient_stacks(None);
                self.apply_selections(&next);
                self.last_action = if extend_selection {
                    format!("{title}（选中）")
                } else {
                    title.to_owned()
                };
            }
            CommandId::MoveToLineEnd => {
                let next = move_to_line_end(&self.edit.text, &norm, extend_selection);
                self.reset_transient_stacks(None);
                self.apply_selections(&next);
                self.last_action = if extend_selection {
                    format!("{title}（选中）")
                } else {
                    title.to_owned()
                };
            }
            CommandId::MoveToFileStart => {
                let next = move_to_file_start(&self.edit.text, &norm, extend_selection);
                self.reset_transient_stacks(None);
                self.apply_selections(&next);
                self.last_action = if extend_selection {
                    format!("{title}（选中）")
                } else {
                    title.to_owned()
                };
            }
            CommandId::MoveToFileEnd => {
                let next = move_to_file_end(&self.edit.text, &norm, extend_selection);
                self.reset_transient_stacks(None);
                self.apply_selections(&next);
                self.last_action = if extend_selection {
                    format!("{title}（选中）")
                } else {
                    title.to_owned()
                };
            }
            CommandId::MoveWordLeft => {
                let next = move_word_left(&self.edit.text, &norm, extend_selection);
                self.reset_transient_stacks(None);
                self.apply_selections(&next);
                self.last_action = if extend_selection {
                    format!("{title}（选中）")
                } else {
                    title.to_owned()
                };
            }
            CommandId::MoveWordRight => {
                let next = move_word_right(&self.edit.text, &norm, extend_selection);
                self.reset_transient_stacks(None);
                self.apply_selections(&next);
                self.last_action = if extend_selection {
                    format!("{title}（选中）")
                } else {
                    title.to_owned()
                };
            }
            CommandId::Copy => {
                // 复制只写系统剪贴板，不改变文本与光标
                let clipboard = extract_clipboard_text(&self.edit.text, &norm);
                if let Some(tx) = tx.as_deref_mut() {
                    tx.copy(clipboard);
                }
                self.last_action = title.to_owned();
            }
            CommandId::Cut => {
                // 先写系统剪贴板，再把文本变更压入原有撤销栈
                let (clipboard, res) = cut_to_clipboard(&self.edit.text, &norm);
                if let Some(tx) = tx.as_deref_mut() {
                    tx.copy(clipboard);
                }
                self.commit_text_edit(res, &title);
            }
            CommandId::DeleteLine => {
                let res = delete_lines(&self.edit.text, &norm);
                self.commit_text_edit(res, title);
            }
            CommandId::DuplicateLine => {
                let res = duplicate_lines(&self.edit.text, &norm);
                self.commit_text_edit(res, title);
            }
            CommandId::SplitLine => {
                let res = split_lines(&self.edit.text, &norm);
                self.commit_text_edit(res, title);
            }
            CommandId::JoinLines => {
                let res = join_lines(&self.edit.text, &norm);
                self.commit_text_edit(res, title);
            }
            CommandId::InsertLineBelow => {
                let res = insert_line_below(&self.edit.text, &norm);
                self.commit_text_edit(res, title);
            }
            CommandId::InsertLineAbove => {
                let res = insert_line_above(&self.edit.text, &norm);
                self.commit_text_edit(res, title);
            }
            CommandId::MoveLineUp => {
                let res = move_lines(true, &self.edit.text, &norm);
                self.commit_text_edit(res, title);
            }
            CommandId::MoveLineDown => {
                let res = move_lines(false, &self.edit.text, &norm);
                self.commit_text_edit(res, title);
            }
            CommandId::ToggleLineComment => {
                let res = toggle_line_comments(
                    &self.edit.text,
                    &norm,
                    self.language.comment_prefix(),
                );
                self.commit_text_edit(res, title);
            }
            CommandId::FormatCode => {
                let res = format_document(self.language, &self.edit.text, &norm);
                self.commit_text_edit(res, title);
            }
            CommandId::CloneCaretBelow | CommandId::CloneCaretAbove => {
                let down = command_id == CommandId::CloneCaretBelow;
                let (next_sels, next_anchor) = update_column_carets(
                    down,
                    &self.edit.text,
                    &norm,
                    self.column_caret_anchor,
                );
                self.reset_transient_stacks(Some("column"));
                self.column_caret_anchor = Some(next_anchor);
                self.apply_selections(&next_sels);
                self.last_action = format!("{title}（{} 光标）", next_sels.len());
            }
            CommandId::SelectNextOccurrence => {
                let next_sels = select_next_occurrence(&self.edit.text, &norm);
                if next_sels != norm {
                    self.reset_transient_stacks(Some("occurrence"));
                    self.occurrence_history.push(norm);
                    self.apply_selections(&next_sels);
                }
                self.last_action = format!("{title}（{} 处）", next_sels.len());
            }
            CommandId::UnselectOccurrence => {
                // 优先从历史栈回退，无栈时收缩最后一个光标或折叠单选区
                let next_sels = if let Some(prev) = self.occurrence_history.pop() {
                    prev
                } else if norm.len() > 1 {
                    norm[..norm.len() - 1].to_vec()
                } else if !primary.is_collapsed() {
                    vec![SelectionRange::collapsed(primary.active)]
                } else {
                    norm
                };
                self.reset_transient_stacks(Some("occurrence"));
                self.apply_selections(&next_sels);
                self.last_action = format!("{title}（{} 处）", next_sels.len());
            }
            CommandId::SelectAllOccurrences => {
                let next_sels = select_all_occurrences(&self.edit.text, &norm);
                self.reset_transient_stacks(None);
                self.apply_selections(&next_sels);
                self.last_action = format!("{title}（{} 处）", next_sels.len());
            }
            CommandId::ExpandSelection => {
                let ast_scopes = if self.capabilities.contains(&LanguageFeature::Ast) {
                    collect_ast_scopes(self.cached_tree.as_ref(), primary.ordered())
                } else {
                    Vec::new()
                };
                let expanded = compute_expanded_selection(
                    &self.edit.text,
                    primary,
                    &self.non_code_ranges,
                    &ast_scopes,
                );
                if expanded != primary {
                    self.reset_transient_stacks(Some("selection"));
                    self.selection_history.push(primary);
                    self.apply_selections(&[expanded]);
                }
                self.last_action = title.to_owned();
            }
            CommandId::ShrinkSelection => {
                if let Some(prev) = self.selection_history.pop() {
                    self.reset_transient_stacks(Some("selection"));
                    self.apply_selections(&[prev]);
                }
                self.last_action = title.to_owned();
            }
            CommandId::JumpToEnclosingOpenBracket => {
                if let Some(open_off) = find_enclosing_open_bracket(
                    primary.active,
                    &self.edit.text,
                    &self.non_code_ranges,
                ) {
                    let next_sel = if extend_selection {
                        SelectionRange {
                            anchor: primary.anchor,
                            active: open_off,
                        }
                    } else {
                        SelectionRange::collapsed(open_off)
                    };
                    self.reset_transient_stacks(Some("bracket"));
                    self.bracket_history.push(primary);
                    self.apply_selections(&[next_sel]);
                }
                self.last_action = title.to_owned();
            }
            CommandId::JumpToInnerBracket => {
                if let Some(prev) = self.bracket_history.pop() {
                    self.reset_transient_stacks(Some("bracket"));
                    self.apply_selections(&[prev]);
                }
                self.last_action = title.to_owned();
            }
            CommandId::JumpToMatchingBracket => {
                if let Some(mate) = find_matching_bracket_offset(
                    primary.active,
                    &self.edit.text,
                    &self.non_code_ranges,
                ) {
                    let next_sel = if extend_selection {
                        SelectionRange {
                            anchor: primary.anchor,
                            active: mate,
                        }
                    } else {
                        SelectionRange::collapsed(mate)
                    };
                    self.reset_transient_stacks(None);
                    self.apply_selections(&[next_sel]);
                }
                self.last_action = title.to_owned();
            }
            CommandId::PrevOutlineItem => {
                if let Some(item) = self
                    .outline_items
                    .iter()
                    .rev()
                    .find(|it| it.offset < primary.active)
                    .cloned()
                {
                    self.reset_transient_stacks(None);
                    self.apply_selections(&[SelectionRange::collapsed(item.offset)]);
                    self.last_action = format!("大纲 ↑: {}", item.name);
                }
            }
            CommandId::NextOutlineItem => {
                if let Some(item) = self
                    .outline_items
                    .iter()
                    .find(|it| it.offset > primary.active)
                    .cloned()
                {
                    self.reset_transient_stacks(None);
                    self.apply_selections(&[SelectionRange::collapsed(item.offset)]);
                    self.last_action = format!("大纲 ↓: {}", item.name);
                }
            }
        }

        // 若从右侧边栏按钮触发且未打开浮层，自动将焦点归还代码编辑器
        if from_sidebar && self.active_overlay == ActiveOverlay::None {
            if let Some(tx) = tx {
                tx.focus(KEY_CODE_EDITOR, false);
            }
        }
    }

    // 处理窗口级物理快捷键拦截：返回 true 表示事件已被消费
    pub fn handle_window_key_capture(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        // 正在录制单条快捷键时放行给录制控件自身的 on_physical_input 处理
        if self.recording_command.is_some() {
            return false;
        }
        // 输入法组词过程中绝不拦截按键
        if self.edit.is_composing() {
            return false;
        }

        // 若大纲弹窗开启，用键盘上下/回车/Esc 直接驱动条目选择
        if self.active_overlay == ActiveOverlay::Outline {
            match ev.key {
                Key::Escape if !ev.mods.cmd && !ev.mods.ctrl && !ev.mods.alt => {
                    self.close_overlay(Some(tx));
                    return true;
                }
                Key::Up if !self.outline_items.is_empty() => {
                    let len = self.outline_items.len();
                    self.outline_selected_index = (self.outline_selected_index + len - 1) % len;
                    return true;
                }
                Key::Down if !self.outline_items.is_empty() => {
                    let len = self.outline_items.len();
                    self.outline_selected_index = (self.outline_selected_index + 1) % len;
                    return true;
                }
                Key::Enter => {
                    self.select_outline_index(self.outline_selected_index, Some(tx));
                    return true;
                }
                _ => {}
            }
        }

        // 从 Tx 读取底层物理键码；无物理键码则放行
        let Some(phys_code) = tx.physical_key() else {
            return false;
        };
        let mods = crate::keymap::mods_to_modifiers(ev.mods);

        // 当浮层开启时，无修饰 Escape 优先关闭浮层
        if self.active_overlay != ActiveOverlay::None
            && phys_code == PhysicalKeyCode::Escape
            && mods.is_empty()
        {
            self.close_overlay(Some(tx));
            return true;
        }

        // 在当前语言能力裁剪后的命令表中匹配快捷键
        let Some(matched) =
            match_command(&self.keymap, &self.specs, &self.capabilities, phys_code, &mods)
        else {
            return false;
        };

        // 查找命令元信息并校验编辑器焦点要求
        let Some(spec) = find_spec(&self.specs, matched.command_id) else {
            return false;
        };
        let editor_focused = tx.focus_within(KEY_CODE_EDITOR) || self.edit.focused;
        if spec.requires_editor_focus && !editor_focused {
            return false;
        }

        // 大纲打开时再按 ShowOutline 直接关闭；其他命令交给浮层本身
        if self.active_overlay == ActiveOverlay::Outline {
            if matched.command_id == CommandId::ShowOutline {
                self.close_overlay(Some(tx));
                return true;
            }
            return false;
        }

        // 执行匹配到的编辑器命令并消费该按键事件
        self.execute_command(
            matched.command_id,
            matched.extend_selection,
            false,
            Some(tx),
        );
        true
    }

    // 处理右侧边栏单条快捷键的物理按键录制事件
    pub fn handle_record_physical(
        &mut self,
        cmd_id: CommandId,
        event: &PhysicalInput,
        tx: &mut Tx,
    ) -> bool {
        // 只在当前正处于该命令的录制态时拦截输入
        if self.recording_command != Some(cmd_id) {
            return false;
        }
        match event {
            // 窗口失焦自动取消录制
            PhysicalInput::FocusLost => {
                self.recording_command = None;
                false
            }
            // 修饰键变化继续等待主键按下
            PhysicalInput::Modifiers(_) => true,
            // 物理按键按下（非重复按键）时完成录制、取消或清除
            PhysicalInput::Key {
                key,
                mods,
                pressed,
                repeat,
                ..
            } => {
                if !*pressed || *repeat {
                    return true;
                }
                // 单独按下修饰键不结束录制
                if crate::keymap::is_modifier_key(*key) {
                    return true;
                }
                // Esc 取消录制并保持原绑定不变
                if *key == PhysicalKeyCode::Escape && crate::keymap::mods_to_modifiers(*mods).is_empty() {
                    self.recording_command = None;
                    self.last_action = "取消录制快捷键".to_owned();
                    tx.focus(KEY_CODE_EDITOR, false);
                    return true;
                }
                // 退格键清除该命令快捷键（除非同时按了修饰键）
                if *key == PhysicalKeyCode::Backspace
                    && crate::keymap::mods_to_modifiers(*mods).is_empty()
                {
                    self.keymap.bindings.remove(&cmd_id);
                    self.persist_keymap();
                    self.recording_command = None;
                    self.last_action = "已清除快捷键".to_owned();
                    tx.focus(KEY_CODE_EDITOR, false);
                    return true;
                }
                // 构造新的物理按键绑定并保存
                if let Some(new_binding) = binding_from_physical(*key, *mods) {
                    self.keymap.bindings.insert(cmd_id, new_binding);
                    self.persist_keymap();
                    self.recording_command = None;
                    if let Some(spec) = find_spec(&self.specs, cmd_id) {
                        self.last_action = format!(
                            "已更新: {}",
                            display_command_title(spec, &self.capabilities)
                        );
                    }
                    tx.focus(KEY_CODE_EDITOR, false);
                }
                true
            }
        }
    }
}
