// 引入 Tree-sitter 解析器、节点与语法树类型
use tree_sitter::{Node, Parser, Tree};

// 引入纯文本行界与选区辅助函数，用于在格式化时重算光标偏移
use crate::editor_ops::{
    compute_line_bounds, leading_indent_bytes, line_and_column, normalize_selections, offset_at,
    word_range_at,
};
// 引入语言标识、能力枚举、大纲条目与区间数据结构
use crate::types::{
    LanguageFeature, LanguageId, OutlineItem, OutlineItemKind, SelectionRange, TextEditResult,
    TextRange,
};

// 为给定语言创建并配置好语法的 Tree-sitter 解析器（纯文本返回 None）
fn build_parser(lang: LanguageId) -> Option<Parser> {
    // 实例化默认解析器
    let mut parser = Parser::new();
    // 按语言加载对应的 Tree-sitter 语法定义
    let loaded = match lang {
        LanguageId::TypeScript => parser.set_language(&tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into()),
        LanguageId::Rust => parser.set_language(&tree_sitter_rust::LANGUAGE.into()),
        LanguageId::Python => parser.set_language(&tree_sitter_python::LANGUAGE.into()),
        LanguageId::Go => parser.set_language(&tree_sitter_go::LANGUAGE.into()),
        LanguageId::Markdown => parser.set_language(&tree_sitter_md::LANGUAGE.into()),
        LanguageId::PlainText => return None,
    };
    // 语法版本匹配失败时回退为 None，避免崩溃
    if loaded.is_err() {
        return None;
    }
    // 返回已就绪的解析器
    Some(parser)
}

// 使用 Tree-sitter 解析源码文本生成具体语法树（CST）
pub fn parse_tree(lang: LanguageId, text: &str) -> Option<Tree> {
    // 构建解析器并解析完整缓冲区
    let mut parser = build_parser(lang)?;
    parser.parse(text, None)
}

// 判断 Tree-sitter 节点类型是否属于注释或字符串等非代码区间
fn is_non_code_node_kind(lang: LanguageId, kind: &str) -> bool {
    // Markdown 仅把代码块内容与 HTML 注释视作非代码括号干扰源
    if lang == LanguageId::Markdown {
        return matches!(kind, "code_fence_content" | "indented_code_block" | "html_block");
    }
    // 通用代码语言的注释、字符串、模板字面量、字符字面量与正则节点
    matches!(
        kind,
        "comment"
            | "line_comment"
            | "block_comment"
            | "string"
            | "string_literal"
            | "raw_string_literal"
            | "interpreted_string_literal"
            | "template_string"
            | "char_literal"
            | "regex"
    )
}

// 从 Tree-sitter CST 收集所有非代码区间（注释、字符串等），供括号匹配跳过假括号
pub fn collect_non_code_ranges(lang: LanguageId, tree: Option<&Tree>) -> Vec<TextRange> {
    // 无语法树时返回空列表
    let Some(tree) = tree else {
        return Vec::new();
    };
    // 采用显式栈深度遍历整棵语法树
    let mut ranges = Vec::new();
    let mut stack = vec![tree.root_node()];
    while let Some(node) = stack.pop() {
        // 命中非代码节点后记录区间并跳过其子节点，避免重复嵌套
        if is_non_code_node_kind(lang, node.kind()) {
            ranges.push(TextRange::new(node.start_byte(), node.end_byte()));
            continue;
        }
        // 逆序压栈以保持正序遍历
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.children(&mut cursor).collect();
        for child in children.into_iter().rev() {
            stack.push(child);
        }
    }
    // 按起始字节排序后返回
    ranges.sort_by_key(|r| (r.start, r.end));
    ranges
}

// 基于 Tree-sitter CST 提取覆盖指定选区的全部祖先作用域区间
pub fn collect_ast_scopes(tree: Option<&Tree>, selection: TextRange) -> Vec<TextRange> {
    // 无语法树时返回空列表
    let Some(tree) = tree else {
        return Vec::new();
    };
    // 定位包裹当前选区的最小具名节点
    let root = tree.root_node();
    let start = selection.start.min(root.end_byte());
    let end = selection.end.min(root.end_byte());
    let Some(mut node) = root.descendant_for_byte_range(start, end) else {
        return Vec::new();
    };

    // 沿父节点链向上收集所有非单字符匿名标点叶节点的字节区间
    let mut scopes = Vec::new();
    loop {
        let len = node.end_byte().saturating_sub(node.start_byte());
        // 跳过孤立单字符匿名标点叶节点（例如单独的 {、}、(、)、[、]）
        let is_single_punct_leaf = !node.is_named() && node.child_count() == 0 && len <= 1;
        if len > 0 && !is_single_punct_leaf {
            scopes.push(TextRange::new(node.start_byte(), node.end_byte()));
        }
        match node.parent() {
            Some(parent) => node = parent,
            None => break,
        }
    }
    // 返回从内到外的作用域列表
    scopes
}

// 计算当前光标所处的 AST 节点类型名（纯文本下退化展示词/行/文本区间）
pub fn current_node_type(
    lang: LanguageId,
    tree: Option<&Tree>,
    selection: SelectionRange,
    text: &str,
) -> String {
    // 纯文本模式下按选区/单词/整行状态返回可读区间名
    if !lang.capabilities().contains(&LanguageFeature::Ast) {
        let ordered = selection.ordered();
        if !ordered.is_empty() {
            return if text[ordered.start..ordered.end].contains('\n') {
                "block".to_owned()
            } else {
                "selection".to_owned()
            };
        }
        if word_range_at(ordered.start, text).is_some() {
            return "word".to_owned();
        }
        return "line".to_owned();
    }

    // 有语法树时定位覆盖选区或光标的最小具名 CST 节点
    let Some(tree) = tree else {
        return "document".to_owned();
    };
    let ordered = selection.ordered();
    let probe_end = if ordered.is_empty() && ordered.start < text.len() {
        // 折叠光标尝试向后探测一个字符以便命中紧邻标识符
        let next_len = text[ordered.start..].chars().next().map_or(0, char::len_utf8);
        ordered.start + next_len
    } else {
        ordered.end
    };
    // 优先取具名节点类型，未命中时回退到节点自身 kind
    let root = tree.root_node();
    let node = root
        .named_descendant_for_byte_range(ordered.start, probe_end.min(root.end_byte()))
        .or_else(|| root.descendant_for_byte_range(ordered.start, ordered.end.min(root.end_byte())));
    node.map_or_else(|| "document".to_owned(), |n| n.kind().to_owned())
}

// 提取子节点文本的便捷工具函数
fn node_text<'a>(node: Node<'_>, source: &'a str) -> &'a str {
    // 使用安全切片避免非法索引 panic
    source.get(node.start_byte()..node.end_byte()).unwrap_or("")
}

// 从指定节点获取指定字段名对应的文本并去除多余空白
fn field_text(node: Node<'_>, field: &str, source: &str) -> Option<String> {
    // 查找具名字段并截取出文本
    let child = node.child_by_field_name(field)?;
    let raw = node_text(child, source).trim();
    if raw.is_empty() {
        None
    } else {
        Some(raw.to_owned())
    }
}

// 提取文档大纲条目（供 Cmd+F12 弹窗与 Ctrl+Up/Down 快速跳转使用）
pub fn extract_outline_items(
    lang: LanguageId,
    tree: Option<&Tree>,
    text: &str,
) -> Vec<OutlineItem> {
    // 若当前语言不支持大纲或无语法树则返回空集合
    if !lang.capabilities().contains(&LanguageFeature::Outline) {
        return Vec::new();
    }
    let Some(tree) = tree else {
        return Vec::new();
    };

    // 收集结果条目并按语言分支递归遍历 CST
    let mut items = Vec::new();
    let root = tree.root_node();
    match lang {
        LanguageId::TypeScript => collect_ts_outline(root, text, 0, false, &mut items),
        LanguageId::Rust => collect_rust_outline(root, text, 0, false, &mut items),
        LanguageId::Python => collect_python_outline(root, text, 0, false, &mut items),
        LanguageId::Go => collect_go_outline(root, text, 0, &mut items),
        LanguageId::Markdown => collect_md_outline(root, text, &mut items),
        LanguageId::PlainText => {}
    }
    // 按字节偏移稳定排序，确保 Ctrl+Up/Down 顺序准确
    items.sort_by_key(|item| item.offset);
    items
}

// 辅助构造一条 OutlineItem（自动计算 1-based 行号）
fn make_outline_item(
    name: String,
    kind: OutlineItemKind,
    depth: usize,
    offset: usize,
    source: &str,
) -> OutlineItem {
    // 计算 0-based 行号并转为 1-based
    let (line_0, _) = line_and_column(offset, source);
    OutlineItem {
        name,
        kind,
        depth,
        offset,
        line: line_0 + 1,
    }
}

// 递归提取 TypeScript 大纲（接口、类、函数、方法、属性、顶层变量）
fn collect_ts_outline(
    node: Node<'_>,
    source: &str,
    depth: usize,
    in_container: bool,
    out: &mut Vec<OutlineItem>,
) {
    // 遍历当前节点全部子节点
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        match child.kind() {
            // 穿透 export_statement 容器节点
            "export_statement" | "class_body" | "interface_body" | "object_type" => {
                collect_ts_outline(child, source, depth, in_container, out);
            }
            // 接口定义：进入其成员体并递增缩进层级
            "interface_declaration" => {
                if let Some(name) = field_text(child, "name", source) {
                    out.push(make_outline_item(
                        name,
                        OutlineItemKind::Interface,
                        depth,
                        child.start_byte(),
                        source,
                    ));
                }
                collect_ts_outline(child, source, depth + 1, true, out);
            }
            // 类定义：进入类体并递增缩进层级
            "class_declaration" => {
                if let Some(name) = field_text(child, "name", source) {
                    out.push(make_outline_item(
                        name,
                        OutlineItemKind::Class,
                        depth,
                        child.start_byte(),
                        source,
                    ));
                }
                collect_ts_outline(child, source, depth + 1, true, out);
            }
            // 顶层函数声明
            "function_declaration" => {
                if let Some(name) = field_text(child, "name", source) {
                    out.push(make_outline_item(
                        name,
                        OutlineItemKind::Function,
                        depth,
                        child.start_byte(),
                        source,
                    ));
                }
            }
            // 类方法定义
            "method_definition" | "method_signature" => {
                if let Some(name) = field_text(child, "name", source) {
                    out.push(make_outline_item(
                        name,
                        OutlineItemKind::Method,
                        depth,
                        child.start_byte(),
                        source,
                    ));
                }
            }
            // 类字段或接口属性签名
            "public_field_definition" | "property_signature" => {
                if let Some(name) = field_text(child, "name", source) {
                    out.push(make_outline_item(
                        name,
                        OutlineItemKind::Property,
                        depth,
                        child.start_byte(),
                        source,
                    ));
                }
            }
            // 顶层 const/let/var 变量声明
            "lexical_declaration" | "variable_declaration" if !in_container => {
                let mut vcur = child.walk();
                for sub in child.children(&mut vcur) {
                    if sub.kind() == "variable_declarator" {
                        if let Some(name) = field_text(sub, "name", source) {
                            out.push(make_outline_item(
                                name,
                                OutlineItemKind::Variable,
                                depth,
                                sub.start_byte(),
                                source,
                            ));
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

// 递归提取 Rust 大纲（结构体、枚举、Trait、Impl、函数、方法、字段、常量）
fn collect_rust_outline(
    node: Node<'_>,
    source: &str,
    depth: usize,
    in_container: bool,
    out: &mut Vec<OutlineItem>,
) {
    // 遍历当前节点子节点
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        match child.kind() {
            // 结构体或枚举定义
            "struct_item" | "enum_item" => {
                if let Some(name) = field_text(child, "name", source) {
                    out.push(make_outline_item(
                        name,
                        OutlineItemKind::Struct,
                        depth,
                        child.start_byte(),
                        source,
                    ));
                }
                collect_rust_outline(child, source, depth + 1, true, out);
            }
            // Trait 定义
            "trait_item" => {
                if let Some(name) = field_text(child, "name", source) {
                    out.push(make_outline_item(
                        name,
                        OutlineItemKind::Interface,
                        depth,
                        child.start_byte(),
                        source,
                    ));
                }
                collect_rust_outline(child, source, depth + 1, true, out);
            }
            // Impl 实现块：展示类型名并缩进内部方法
            "impl_item" => {
                let target = field_text(child, "type", source).unwrap_or_else(|| "impl".to_owned());
                let title = match field_text(child, "trait", source) {
                    Some(tr) => format!("impl {tr} for {target}"),
                    None => format!("impl {target}"),
                };
                out.push(make_outline_item(
                    title,
                    OutlineItemKind::Class,
                    depth,
                    child.start_byte(),
                    source,
                ));
                collect_rust_outline(child, source, depth + 1, true, out);
            }
            // 函数或关联方法
            "function_item" | "function_signature_item" => {
                if let Some(name) = field_text(child, "name", source) {
                    let kind = if in_container {
                        OutlineItemKind::Method
                    } else {
                        OutlineItemKind::Function
                    };
                    out.push(make_outline_item(
                        name,
                        kind,
                        depth,
                        child.start_byte(),
                        source,
                    ));
                }
            }
            // 结构体字段
            "field_declaration" => {
                if let Some(name) = field_text(child, "name", source) {
                    out.push(make_outline_item(
                        name,
                        OutlineItemKind::Property,
                        depth,
                        child.start_byte(),
                        source,
                    ));
                }
            }
            // 模块级常量或静态变量
            "const_item" | "static_item" if !in_container => {
                if let Some(name) = field_text(child, "name", source) {
                    out.push(make_outline_item(
                        name,
                        OutlineItemKind::Variable,
                        depth,
                        child.start_byte(),
                        source,
                    ));
                }
            }
            // 穿透字段列表与声明列表容器
            "field_declaration_list" | "declaration_list" => {
                collect_rust_outline(child, source, depth, in_container, out);
            }
            _ => {}
        }
    }
}

// 递归提取 Python 大纲（类、方法、函数、属性与模块变量）
fn collect_python_outline(
    node: Node<'_>,
    source: &str,
    depth: usize,
    in_class: bool,
    out: &mut Vec<OutlineItem>,
) {
    // 遍历当前节点子节点
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        match child.kind() {
            // 穿透装饰器定义与块语句容器
            "decorated_definition" | "block" => {
                collect_python_outline(child, source, depth, in_class, out);
            }
            // 类定义
            "class_definition" => {
                if let Some(name) = field_text(child, "name", source) {
                    out.push(make_outline_item(
                        name,
                        OutlineItemKind::Class,
                        depth,
                        child.start_byte(),
                        source,
                    ));
                }
                collect_python_outline(child, source, depth + 1, true, out);
            }
            // 函数或类方法定义
            "function_definition" => {
                if let Some(name) = field_text(child, "name", source) {
                    let kind = if in_class {
                        OutlineItemKind::Method
                    } else {
                        OutlineItemKind::Function
                    };
                    out.push(make_outline_item(
                        name,
                        kind,
                        depth,
                        child.start_byte(),
                        source,
                    ));
                }
            }
            // 赋值语句或类型注解字段
            "expression_statement" => {
                let mut ecur = child.walk();
                for sub in child.children(&mut ecur) {
                    if sub.kind() == "assignment" {
                        if let Some(left) = sub.child_by_field_name("left") {
                            if left.kind() == "identifier" {
                                let name = node_text(left, source).trim().to_owned();
                                if !name.is_empty() {
                                    let kind = if in_class {
                                        OutlineItemKind::Property
                                    } else {
                                        OutlineItemKind::Variable
                                    };
                                    out.push(make_outline_item(
                                        name,
                                        kind,
                                        depth,
                                        sub.start_byte(),
                                        source,
                                    ));
                                }
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

// 递归提取 Go 大纲（结构体、接口、函数、方法、字段与包级变量）
fn collect_go_outline(
    node: Node<'_>,
    source: &str,
    depth: usize,
    out: &mut Vec<OutlineItem>,
) {
    // 遍历子节点
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        match child.kind() {
            // 类型声明包裹 type_spec
            "type_declaration" => {
                collect_go_outline(child, source, depth, out);
            }
            "type_spec" => {
                if let Some(name) = field_text(child, "name", source) {
                    let is_interface = child
                        .child_by_field_name("type")
                        .is_some_and(|t| t.kind() == "interface_type");
                    let kind = if is_interface {
                        OutlineItemKind::Interface
                    } else {
                        OutlineItemKind::Struct
                    };
                    out.push(make_outline_item(
                        name,
                        kind,
                        depth,
                        child.start_byte(),
                        source,
                    ));
                }
                collect_go_outline(child, source, depth + 1, out);
            }
            // 结构体/接口内部结构与字段
            "struct_type" | "interface_type" | "field_declaration_list" => {
                collect_go_outline(child, source, depth, out);
            }
            "field_declaration" => {
                if let Some(name) = field_text(child, "name", source) {
                    out.push(make_outline_item(
                        name,
                        OutlineItemKind::Property,
                        depth,
                        child.start_byte(),
                        source,
                    ));
                }
            }
            // 顶层函数
            "function_declaration" => {
                if let Some(name) = field_text(child, "name", source) {
                    out.push(make_outline_item(
                        name,
                        OutlineItemKind::Function,
                        depth,
                        child.start_byte(),
                        source,
                    ));
                }
            }
            // 带接收者的方法
            "method_declaration" => {
                if let Some(name) = field_text(child, "name", source) {
                    out.push(make_outline_item(
                        name,
                        OutlineItemKind::Method,
                        depth,
                        child.start_byte(),
                        source,
                    ));
                }
            }
            // 包级变量声明
            "var_declaration" if depth == 0 => {
                let mut vcur = child.walk();
                for sub in child.children(&mut vcur) {
                    if sub.kind() == "var_spec" {
                        if let Some(name) = field_text(sub, "name", source) {
                            out.push(make_outline_item(
                                name,
                                OutlineItemKind::Variable,
                                depth,
                                sub.start_byte(),
                                source,
                            ));
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

// 递归提取 Markdown 标题层级大纲
fn collect_md_outline(node: Node<'_>, source: &str, out: &mut Vec<OutlineItem>) {
    // 深度遍历文档所有 ATX 标题节点
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "atx_heading" {
            let raw = node_text(child, source).trim();
            let hashes = raw.chars().take_while(|&c| c == '#').count();
            let title = raw[hashes..].trim().trim_end_matches('#').trim();
            if !title.is_empty() {
                let depth = hashes.saturating_sub(1);
                out.push(make_outline_item(
                    title.to_owned(),
                    OutlineItemKind::Heading,
                    depth,
                    child.start_byte(),
                    source,
                ));
            }
        } else {
            collect_md_outline(child, source, out);
        }
    }
}

// 统计某一行代码段中净开闭花括号/括号对变化（忽略非代码区间），用于结构化缩进格式化
fn count_line_brace_delta(
    line_start: usize,
    line_end: usize,
    source: &str,
    non_code_ranges: &[TextRange],
) -> (usize, usize) {
    // 统计行首连续右括号数（需先回退缩进）及行内净增括号数
    let bytes = source.as_bytes();
    let mut leading_closes = 0usize;
    let mut seen_non_ws = false;
    let mut open_balance = 0isize;

    for pos in line_start..line_end {
        if non_code_ranges.iter().any(|r| r.contains(pos)) {
            continue;
        }
        let ch = bytes[pos];
        if !seen_non_ws && (ch == b' ' || ch == b'\t') {
            continue;
        }
        if !seen_non_ws {
            seen_non_ws = true;
            if matches!(ch, b'}' | b')' | b']') {
                leading_closes += 1;
            }
        }
        match ch {
            b'{' | b'(' | b'[' => open_balance += 1,
            b'}' | b')' | b']' => open_balance -= 1,
            _ => {}
        }
    }

    // 返回行首先降层级数与该行结束后的净增缩进层级
    (leading_closes, open_balance.max(0) as usize)
}

// 结构化代码格式化（Alt+Cmd+L）：基于 Tree-sitter 非代码区间识别做安全缩进对齐与空白清理，并映射选区位置
pub fn format_document(
    lang: LanguageId,
    text: &str,
    selections: &[SelectionRange],
) -> TextEditResult {
    // 纯文本不支持格式化时原样返回
    let norm = normalize_selections(selections, text);
    if !lang.capabilities().contains(&LanguageFeature::Format) {
        return TextEditResult {
            text: text.to_owned(),
            selections: norm,
        };
    }

    // 解析 AST 并提取非代码区间以保护注释和字符串
    let tree = parse_tree(lang, text);
    let non_code = collect_non_code_ranges(lang, tree.as_ref());
    let bounds = compute_line_bounds(text);

    // 记录每个源行对应的新行内容及前导缩进变化，便于准确映射光标
    let mut formatted_lines: Vec<String> = Vec::with_capacity(bounds.len());
    let mut line_map: Vec<(usize, isize)> = Vec::with_capacity(bounds.len());
    let mut brace_depth = 0usize;
    let mut consecutive_blanks = 0usize;

    // 按语言选择缩进单位
    let indent_unit = match lang {
        LanguageId::TypeScript => "  ",
        LanguageId::Rust | LanguageId::Python => "    ",
        LanguageId::Go => "\t",
        LanguageId::Markdown | LanguageId::PlainText => "",
    };

    for (line_idx, bound) in bounds.iter().enumerate() {
        let raw_line = &text[bound.start..bound.end];
        let trimmed_end = raw_line.trim_end();

        // 保留末尾空行但折叠连续多余空行（代码最多保留 1 个空行，Python 最多 2 个）
        if trimmed_end.trim().is_empty() {
            let max_blanks = if lang == LanguageId::Python { 2 } else { 1 };
            // 文件尾的最后一个空行直接折叠保留 1 个即可
            if line_idx + 1 == bounds.len() {
                formatted_lines.push(String::new());
                line_map.push((formatted_lines.len() - 1, 0));
                break;
            }
            if consecutive_blanks < max_blanks {
                consecutive_blanks += 1;
                formatted_lines.push(String::new());
                line_map.push((formatted_lines.len() - 1, 0));
            } else {
                line_map.push((formatted_lines.len().saturating_sub(1), 0));
            }
            continue;
        }
        consecutive_blanks = 0;

        // 计算原始行首缩进字符数
        let old_indent_bytes = leading_indent_bytes(text, *bound);
        let old_indent_cols = raw_line[..old_indent_bytes].chars().count();

        let new_line = match lang {
            // 花括号语言使用 AST 非代码保护的括号深度重排缩进
            LanguageId::TypeScript | LanguageId::Rust | LanguageId::Go => {
                let (leading_closes, net_opens) =
                    count_line_brace_delta(bound.start, bound.end, text, &non_code);
                let line_depth = brace_depth.saturating_sub(leading_closes);
                let content = trimmed_end.trim_start();
                let new_indent = indent_unit.repeat(line_depth);
                // 计算整行实际净括号变化
                let mut net = 0isize;
                for pos in bound.start..bound.end {
                    if non_code.iter().any(|r| r.contains(pos)) {
                        continue;
                    }
                    match text.as_bytes()[pos] {
                        b'{' | b'(' | b'[' => net += 1,
                        b'}' | b')' | b']' => net -= 1,
                        _ => {}
                    }
                }
                let _ = net_opens;
                brace_depth = (brace_depth as isize + net).max(0) as usize;
                format!("{new_indent}{content}")
            }
            // Python 保留语义缩进，仅清理行尾空格
            LanguageId::Python => trimmed_end.to_owned(),
            // Markdown 清理行尾空格并规范 ATX 标题空格
            LanguageId::Markdown => {
                let trimmed = trimmed_end;
                if trimmed.starts_with('#') {
                    let hashes = trimmed.chars().take_while(|&c| c == '#').count();
                    let rest = trimmed[hashes..].trim_start();
                    if !rest.is_empty() && hashes <= 6 {
                        format!("{} {rest}", "#".repeat(hashes))
                    } else {
                        trimmed.to_owned()
                    }
                } else {
                    trimmed.to_owned()
                }
            }
            LanguageId::PlainText => trimmed_end.to_owned(),
        };

        // 记录缩进列差值以便后续光标同步定位
        let new_indent_cols = new_line
            .chars()
            .take_while(|ch| *ch == ' ' || *ch == '\t')
            .count();
        let col_delta = new_indent_cols as isize - old_indent_cols as isize;
        formatted_lines.push(new_line);
        line_map.push((formatted_lines.len() - 1, col_delta));
    }

    // 组合格式化后全文并映射回选区位置
    let new_text = formatted_lines.join("\n");
    let map_offset = |orig: usize| -> usize {
        let (line, col) = line_and_column(orig, text);
        let &(new_line, col_delta) = line_map.get(line).unwrap_or(&(0, 0));
        let next_col = (col as isize + col_delta).max(0) as usize;
        offset_at(new_line, next_col, &new_text)
    };

    let next_sels: Vec<SelectionRange> = norm
        .into_iter()
        .map(|sel| SelectionRange {
            anchor: map_offset(sel.anchor),
            active: map_offset(sel.active),
        })
        .collect();
    let final_sels = normalize_selections(&next_sels, &new_text);

    TextEditResult {
        text: new_text,
        selections: final_sels,
    }
}

// 为每种语言提供包含复杂嵌套、注释假括号与重复词的开箱即用示例文本
pub fn sample_code(lang: LanguageId) -> &'static str {
    // 按语言返回对应高质量示例代码
    match lang {
        LanguageId::TypeScript => {
            r#"// 示例：包含 (注释里的假括号) 与嵌套结构，用于测试 AST 与括号跳转
export interface TaskItem {
  id: number
  title: string
  tags: string[]
}

export class TaskFormatter {
  private readonly prefix: string

  constructor(prefix: string) {
    this.prefix = prefix
  }

  formatItem(item: TaskItem): string {
    const cleanTitle = item.title.trim()
    // 字符串中的 "[测试]" 不应干扰外层括号匹配
    return `[${this.prefix}] ${cleanTitle} (${item.tags.length})`
  }

  renderAll(items: TaskItem[]): string[] {
    const activeItems = items.filter((item) => {
      return item.title.length > 0 && item.tags.length > 0
    })

    return activeItems.map((item) => this.formatItem(item))
  }
}

const sampleItems: TaskItem[] = [
  { id: 1, title: "实现 AST 扩大选区", tags: ["ast", "select"] },
  { id: 2, title: "支持 IDEA 可逆多光标", tags: ["cursor", "keymap"] },
  { id: 3, title: "高亮全部匹配标识符", tags: ["highlight", "search"] },
]

const formatter = new TaskFormatter("IDEA")
for (const line of formatter.renderAll(sampleItems)) {
  console.log(line)
}
"#
        }
        LanguageId::Rust => {
            r#"// 示例：包含 (注释里的假括号) 与嵌套结构，演示 Rust AST、大纲与括号匹配
pub struct TaskItem {
    pub id: u32,
    pub title: String,
    pub tags: Vec<String>,
}

pub trait Summary {
    fn summarize(&self) -> String;
}

pub struct TaskFormatter {
    prefix: String,
}

impl TaskFormatter {
    pub fn new(prefix: &str) -> Self {
        Self {
            prefix: prefix.to_owned(),
        }
    }

    pub fn format_item(&self, item: &TaskItem) -> String {
        let clean = item.title.trim();
        // 字符串中的 "[测试]" 不应干扰外层括号匹配
        format!("[{}] {} ({})", self.prefix, clean, item.tags.len())
    }

    pub fn render_all(&self, items: &[TaskItem]) -> Vec<String> {
        items
            .iter()
            .filter(|item| !item.title.is_empty() && !item.tags.is_empty())
            .map(|item| self.format_item(item))
            .collect()
    }
}

const DEFAULT_TAG: &str = "IDEA";

fn main() {
    let items = vec![
        TaskItem { id: 1, title: "AST 扩大选区".into(), tags: vec!["ast".into()] },
        TaskItem { id: 2, title: "可逆多光标".into(), tags: vec!["cursor".into()] },
    ];
    let formatter = TaskFormatter::new(DEFAULT_TAG);
    for line in formatter.render_all(&items) {
        println!("{line}");
    }
}
"#
        }
        LanguageId::Python => {
            r#"# 示例：包含 (注释里的假括号) 与缩进块，演示 Python 大纲与编辑操作
from dataclasses import dataclass


@dataclass
class TaskItem:
    id: int
    title: str
    tags: list[str]


class TaskFormatter:
    prefix: str

    def __init__(self, prefix: str) -> None:
        self.prefix = prefix

    def format_item(self, item: TaskItem) -> str:
        clean_title = item.title.strip()
        # 字符串中的 "[测试]" 不应干扰括号匹配
        return f"[{self.prefix}] {clean_title} ({len(item.tags)})"

    def render_all(self, items: list[TaskItem]) -> list[str]:
        active = [item for item in items if item.title and item.tags]
        return [self.format_item(item) for item in active]


sample_items = [
    TaskItem(1, "实现 Python 语法高亮", ["python", "outline"]),
    TaskItem(2, "支持 IDEA 可逆多光标", ["cursor", "keymap"]),
    TaskItem(3, "演示字段上下快速跳转", ["ctrl-up", "ctrl-down"]),
]

formatter = TaskFormatter("IDEA")
for text in formatter.render_all(sample_items):
    print(text)
"#
        }
        LanguageId::Go => {
            r#"// 示例：包含 (注释里的假括号) 与结构体，演示 Go 大纲与字段跳转
package main

import (
	"fmt"
	"strings"
)

type TaskItem struct {
	ID    int
	Title string
	Tags  []string
}

type TaskFormatter struct {
	prefix string
}

func (f *TaskFormatter) FormatItem(item TaskItem) string {
	cleanTitle := strings.TrimSpace(item.Title)
	// 字符串中的 "[测试]" 不应干扰括号匹配
	return fmt.Sprintf("[%s] %s (%d)", f.prefix, cleanTitle, len(item.Tags))
}

func (f *TaskFormatter) RenderAll(items []TaskItem) []string {
	result := make([]string, 0, len(items))
	for _, item := range items {
		if item.Title != "" && len(item.Tags) > 0 {
			result = append(result, f.FormatItem(item))
		}
	}
	return result
}

var sampleItems = []TaskItem{
	{ID: 1, Title: "实现 Go 结构体大纲", Tags: []string{"go", "struct"}},
	{ID: 2, Title: "支持 Ctrl+上下跳字段", Tags: []string{"outline", "jump"}},
}

func main() {
	formatter := &TaskFormatter{prefix: "IDEA"}
	for _, line := range formatter.RenderAll(sampleItems) {
		fmt.Println(line)
	}
}
"#
        }
        LanguageId::Markdown => {
            r#"# IDEA 风格编辑器 Markdown 全览

这份文档展示 **Markdown** 大纲层级与结构编辑能力：
可体验 `⌘F12` 标题大纲、`⌃↑/⌃↓` 章节跳转与 `⌘E` 扩选。

## 1. 核心导航与选区

- 按 `⌘←` 在缩进处触发 Smart Home
- 按 `⌘[` / `⌘]` 在 `[链接文本](https://example.com)` 括号间跳转

### 1.1 多光标演示

```rust
let caret_mode = "reversible";
let caret_count = 3;
```

## 2. 纯文本对比模式

切换到 `Plain Text` 后，注释、大纲与格式化命令会自动裁剪并放行物理按键。
"#
        }
        LanguageId::PlainText => {
            r#"纯文本模式示例（已关闭注释、大纲、AST 与格式化插件能力）

1. 试试按 ⌘E / ⇧⌘E：无 AST 时自动退化为「词 -> 行 -> 段落 -> 全文」层级扩选。
2. 试试按 ⌃⇧↓ / ⌃⇧↑：多光标列扩展依然可用，且跨短行记忆目标列。
3. 试试按 ⌘/、⌥⌘L 或 ⌘F12：因纯文本无相应能力，按键被自动裁剪放行，右侧边栏也已隐藏对应条目。

第一段摘要：多光标编辑与通用行操作（⌘Y 删行、⌘D 复制行、⌥↑/↓ 移行、⌘G 跳行）在纯文本下依然全量可用。
"#
        }
    }
}
