// 引入哈希集合与哈希映射，用于行号去重及注释偏移调整
use std::collections::{HashMap, HashSet};

// 引入本项目的文本区间、选区、列光标锚点与编辑结果类型
use crate::types::{ColumnCaretAnchor, SelectionRange, TextEditResult, TextRange};

// 将任意字节偏移安全钳制到给定文本的合法 UTF-8 字符边界上
pub fn clamp_char_boundary(text: &str, offset: usize) -> usize {
    // 先限制在文本总字节长度以内
    let mut pos = offset.min(text.len());
    // 若落在多字节 UTF-8 字符内部，则向前回退到字符起始边界
    while pos > 0 && !text.is_char_boundary(pos) {
        pos -= 1;
    }
    // 返回合法字符边界位置
    pos
}

// 计算文本中每一行的闭开字节边界 [start, end)（不含末尾换行符）
pub fn compute_line_bounds(text: &str) -> Vec<TextRange> {
    // 预分配常见行数的边界向量
    let mut bounds = Vec::new();
    // 记录当前行的起始字节偏移
    let mut line_start = 0;
    // 逐字节扫描换行符位置
    for (idx, byte) in text.bytes().enumerate() {
        // 遇到 '\n' 时闭合上一行并开启下一行
        if byte == b'\n' {
            bounds.push(TextRange::new(line_start, idx));
            line_start = idx + 1;
        }
    }
    // 压入最后一行（即使文本以换行符结尾也有一个空尾行）
    bounds.push(TextRange::new(line_start, text.len()));
    // 返回完整行边界列表
    bounds
}

// 将字节偏移转换为 0-based 行号与按字符计数的逻辑列号
pub fn line_and_column(offset: usize, text: &str) -> (usize, usize) {
    // 先确保偏移落在合法字符边界
    let safe = clamp_char_boundary(text, offset);
    // 计算全部行边界
    let bounds = compute_line_bounds(text);
    // 查找包含该偏移的行区间
    for (idx, bound) in bounds.iter().enumerate() {
        if safe >= bound.start && safe <= bound.end {
            // 统计从行首到光标处的 Unicode 字符数量作为逻辑列号
            let col = text[bound.start..safe].chars().count();
            return (idx, col);
        }
    }
    // 兜底返回末行末尾
    let last_idx = bounds.len().saturating_sub(1);
    let last_bound = bounds[last_idx];
    (last_idx, text[last_bound.start..last_bound.end].chars().count())
}

// 根据 0-based 行号与字符列号计算对应的合法 UTF-8 字节偏移
pub fn offset_at(line: usize, column: usize, text: &str) -> usize {
    // 计算所有行边界并钳制目标行号
    let bounds = compute_line_bounds(text);
    let safe_line = line.min(bounds.len().saturating_sub(1));
    let bound = bounds[safe_line];
    // 在该行切片内前进指定字符数，超出则停在行尾
    let line_slice = &text[bound.start..bound.end];
    let byte_in_line = line_slice
        .char_indices()
        .nth(column)
        .map_or(line_slice.len(), |(idx, _)| idx);
    // 返回文档绝对字节偏移
    bound.start + byte_in_line
}

// 计算某行行首前导空白（空格或制表符）占用的字节长度
pub fn leading_indent_bytes(text: &str, bound: TextRange) -> usize {
    // 截取当前行切片
    let slice = &text[bound.start..bound.end];
    // 统计连续空格与 Tab 的字节数
    slice
        .bytes()
        .take_while(|b| *b == b' ' || *b == b'\t')
        .count()
}

// 规范化多光标选区列表：钳制边界、按位置排序并合并重叠/碰撞的选区
pub fn normalize_selections(selections: &[SelectionRange], text: &str) -> Vec<SelectionRange> {
    // 空集合时退化为文件头单光标
    if selections.is_empty() {
        return vec![SelectionRange::collapsed(0)];
    }
    // 逐个钳制 anchor 与 active 到合法字符边界
    let mut clamped: Vec<SelectionRange> = selections
        .iter()
        .map(|sel| SelectionRange {
            anchor: clamp_char_boundary(text, sel.anchor),
            active: clamp_char_boundary(text, sel.active),
        })
        .collect();
    // 按有序起点升序排列，起点相同按终点升序
    clamped.sort_by_key(|sel| {
        let r = sel.ordered();
        (r.start, r.end)
    });

    // 合并重叠或相同位置的选区，保留相邻不重叠的非空选区
    let mut merged: Vec<SelectionRange> = Vec::with_capacity(clamped.len());
    for current in clamped {
        if let Some(last) = merged.last_mut() {
            let prev_r = last.ordered();
            let cur_r = current.ordered();
            let prev_empty = prev_r.is_empty();
            let cur_empty = cur_r.is_empty();
            // 仅当两光标重合、光标落入选区内或两选区区间交叠时合并
            let overlaps = if prev_empty && cur_empty {
                prev_r.start == cur_r.start
            } else if !prev_empty && !cur_empty {
                cur_r.start < prev_r.end
            } else {
                cur_r.start >= prev_r.start && cur_r.end <= prev_r.end
            };
            if overlaps {
                let start = prev_r.start.min(cur_r.start);
                let end = prev_r.end.max(cur_r.end);
                let backward = last.active < last.anchor || current.active < current.anchor;
                *last = if backward {
                    SelectionRange {
                        anchor: end,
                        active: start,
                    }
                } else {
                    SelectionRange {
                        anchor: start,
                        active: end,
                    }
                };
                continue;
            }
        }
        // 不重叠则保留为独立选区
        merged.push(current);
    }
    // 返回归一化后的选区列表
    merged
}

// 提取全部选区覆盖到的去重有序行号列表
pub fn unique_selected_lines(text: &str, selections: &[SelectionRange]) -> Vec<usize> {
    // 先计算行边界
    let bounds = compute_line_bounds(text);
    // 用集合收集不重复的行号
    let mut lines = HashSet::new();
    for sel in normalize_selections(selections, text) {
        let range = sel.ordered();
        let (start_line, _) = line_and_column(range.start, text);
        let (mut end_line, _) = line_and_column(range.end, text);
        // 若非空选区恰好止于下一行第 0 列，则不计入下一行
        if range.end > range.start && bounds.get(end_line).is_some_and(|b| b.start == range.end) {
            end_line = end_line.saturating_sub(1);
        }
        // 将起止之间的所有行加入集合
        for line_idx in start_line..=start_line.max(end_line) {
            lines.insert(line_idx);
        }
    }
    // 排序输出行号列表
    let mut sorted: Vec<usize> = lines.into_iter().collect();
    sorted.sort_unstable();
    sorted
}

// 判断字符是否属于标识符词字符（字母、数字、下划线、美元符与常见中文汉字）
fn is_word_char(ch: char) -> bool {
    // 涵盖 ASCII 字母数字、_、$ 以及 Unicode 字母/数字/CJK 统一表意文字
    ch.is_alphanumeric() || ch == '_' || ch == '$' || ('\u{4E00}'..='\u{9FFF}').contains(&ch)
}

// 对字符进行分词类别划分：空白、词字符或标点
#[derive(Clone, Copy, PartialEq, Eq)]
enum CharCategory {
    // 空白符
    Space,
    // 单词字符
    Word,
    // 标点符号
    Punct,
}

// 获取字符所属分词类别
fn char_category(ch: char) -> CharCategory {
    // 先判空白再判词字符，其余为标点
    if ch.is_whitespace() {
        CharCategory::Space
    } else if is_word_char(ch) {
        CharCategory::Word
    } else {
        CharCategory::Punct
    }
}

// 查找指定字节位置所在的完整单词范围
pub fn word_range_at(offset: usize, text: &str) -> Option<TextRange> {
    // 空文本直接返回 None
    if text.is_empty() {
        return None;
    }
    // 钳制到字符边界
    let safe = clamp_char_boundary(text, offset);
    // 优先检查当前位置右侧字符；若非词字符则尝试左侧紧邻字符
    let anchor_start = if safe < text.len() {
        let ch = text[safe..].chars().next()?;
        if is_word_char(ch) {
            safe
        } else if safe > 0 {
            let (prev_idx, prev_ch) = text[..safe].char_indices().next_back()?;
            if is_word_char(prev_ch) {
                prev_idx
            } else {
                return None;
            }
        } else {
            return None;
        }
    } else if safe > 0 {
        let (prev_idx, prev_ch) = text[..safe].char_indices().next_back()?;
        if is_word_char(prev_ch) {
            prev_idx
        } else {
            return None;
        }
    } else {
        return None;
    };

    // 向左扩展直到遇到非词字符
    let mut start = anchor_start;
    while start > 0 {
        let Some((prev_idx, prev_ch)) = text[..start].char_indices().next_back() else {
            break;
        };
        if is_word_char(prev_ch) {
            start = prev_idx;
        } else {
            break;
        }
    }
    // 向右扩展直到遇到非词字符
    let mut end = anchor_start;
    for (rel_idx, ch) in text[anchor_start..].char_indices() {
        if is_word_char(ch) {
            end = anchor_start + rel_idx + ch.len_utf8();
        } else {
            break;
        }
    }
    // 返回词字节范围
    Some(TextRange::new(start, end))
}

// 在全文中查找指定子串的所有不重叠匹配区间
pub fn search_ranges(query: &str, text: &str) -> Vec<TextRange> {
    // 空查询返回空列表
    if query.is_empty() {
        return Vec::new();
    }
    // 利用标准库 match_indices 收集所有不重叠匹配字节范围
    text.match_indices(query)
        .map(|(start, slice)| TextRange::new(start, start + slice.len()))
        .collect()
}

// 计算当前单光标或选区对应的全文同词高亮区间集合
pub fn current_occurrence_ranges(
    primary: SelectionRange,
    text: &str,
) -> Vec<TextRange> {
    // 若已有非空单行选区则直接按选中内容查找；否则取光标所在单词
    let ordered = primary.ordered();
    let needle = if !ordered.is_empty() {
        let slice = &text[ordered.start..ordered.end];
        if slice.contains('\n') {
            return Vec::new();
        }
        slice
    } else if let Some(word) = word_range_at(ordered.start, text) {
        &text[word.start..word.end]
    } else {
        return Vec::new();
    };
    // 只有全文出现至少 2 次时才展示同词高亮以保持视觉干净
    let matches = search_ranges(needle, text);
    if matches.len() >= 2 {
        matches
    } else {
        Vec::new()
    }
}

// Smart Home 行首跳转（在首个非空白字符与第 0 列间切换，支持扩选）
pub fn move_to_line_start(
    text: &str,
    selections: &[SelectionRange],
    extend: bool,
) -> Vec<SelectionRange> {
    // 计算行边界
    let bounds = compute_line_bounds(text);
    // 对每个选区分别计算 Smart Home 目标偏移
    normalize_selections(selections, text)
        .into_iter()
        .map(|sel| {
            let (line, _) = line_and_column(sel.active, text);
            let bound = bounds[line];
            let smart_offset = bound.start + leading_indent_bytes(text, bound);
            let target = if sel.active == smart_offset {
                bound.start
            } else {
                smart_offset
            };
            if extend {
                SelectionRange {
                    anchor: sel.anchor,
                    active: target,
                }
            } else {
                SelectionRange::collapsed(target)
            }
        })
        .collect()
}

// 跳到当前行尾（支持扩选）
pub fn move_to_line_end(
    text: &str,
    selections: &[SelectionRange],
    extend: bool,
) -> Vec<SelectionRange> {
    // 计算行边界
    let bounds = compute_line_bounds(text);
    // 每个选区定位到所在行尾
    normalize_selections(selections, text)
        .into_iter()
        .map(|sel| {
            let (line, _) = line_and_column(sel.active, text);
            let target = bounds[line].end;
            if extend {
                SelectionRange {
                    anchor: sel.anchor,
                    active: target,
                }
            } else {
                SelectionRange::collapsed(target)
            }
        })
        .collect()
}

// 跳到文件头（支持扩选）
pub fn move_to_file_start(
    text: &str,
    selections: &[SelectionRange],
    extend: bool,
) -> Vec<SelectionRange> {
    // 非扩选直接折叠到字节 0
    if !extend {
        return vec![SelectionRange::collapsed(0)];
    }
    // 扩选时保留首个选区锚点并拉到字节 0
    let norm = normalize_selections(selections, text);
    let anchor = norm.first().map_or(0, |s| s.anchor);
    vec![SelectionRange { anchor, active: 0 }]
}

// 跳到文件尾（支持扩选）
pub fn move_to_file_end(
    text: &str,
    selections: &[SelectionRange],
    extend: bool,
) -> Vec<SelectionRange> {
    // 非扩选直接折叠到文本末尾
    if !extend {
        return vec![SelectionRange::collapsed(text.len())];
    }
    // 扩选时保留末尾选区锚点并拉到文本末尾
    let norm = normalize_selections(selections, text);
    let anchor = norm.last().map_or(0, |s| s.anchor);
    vec![SelectionRange {
        anchor,
        active: text.len(),
    }]
}

// 向左跨过一个词边界
fn step_word_left(text: &str, offset: usize) -> usize {
    // 先钳制偏移
    let mut pos = clamp_char_boundary(text, offset);
    // 先跳过光标左侧紧邻的空白符
    while pos > 0 {
        let Some((prev_idx, ch)) = text[..pos].char_indices().next_back() else {
            break;
        };
        if ch.is_whitespace() {
            pos = prev_idx;
        } else {
            break;
        }
    }
    // 再跨越同类别的词字符或标点字符
    if pos > 0 {
        if let Some((_, first_ch)) = text[..pos].char_indices().next_back() {
            let cat = char_category(first_ch);
            while pos > 0 {
                let Some((prev_idx, ch)) = text[..pos].char_indices().next_back() else {
                    break;
                };
                if char_category(ch) == cat {
                    pos = prev_idx;
                } else {
                    break;
                }
            }
        }
    }
    // 返回向左跳转后的位置
    pos
}

// 向右跨过一个词边界
fn step_word_right(text: &str, offset: usize) -> usize {
    // 先钳制偏移
    let mut pos = clamp_char_boundary(text, offset);
    // 先跳过光标右侧紧邻的空白符
    while pos < text.len() {
        let Some(ch) = text[pos..].chars().next() else {
            break;
        };
        if ch.is_whitespace() {
            pos += ch.len_utf8();
        } else {
            break;
        }
    }
    // 再跨越同类别的词字符或标点字符
    if pos < text.len() {
        if let Some(first_ch) = text[pos..].chars().next() {
            let cat = char_category(first_ch);
            while pos < text.len() {
                let Some(ch) = text[pos..].chars().next() else {
                    break;
                };
                if char_category(ch) == cat {
                    pos += ch.len_utf8();
                } else {
                    break;
                }
            }
        }
    }
    // 返回向右跳转后的位置
    pos
}

// 前跳一个词（支持多光标与扩选）
pub fn move_word_left(
    text: &str,
    selections: &[SelectionRange],
    extend: bool,
) -> Vec<SelectionRange> {
    // 对每个选区执行向左词步进
    normalize_selections(selections, text)
        .into_iter()
        .map(|sel| {
            let next = step_word_left(text, sel.active);
            if extend {
                SelectionRange {
                    anchor: sel.anchor,
                    active: next,
                }
            } else {
                SelectionRange::collapsed(next)
            }
        })
        .collect()
}

// 后跳一个词（支持多光标与扩选）
pub fn move_word_right(
    text: &str,
    selections: &[SelectionRange],
    extend: bool,
) -> Vec<SelectionRange> {
    // 对每个选区执行向右词步进
    normalize_selections(selections, text)
        .into_iter()
        .map(|sel| {
            let next = step_word_right(text, sel.active);
            if extend {
                SelectionRange {
                    anchor: sel.anchor,
                    active: next,
                }
            } else {
                SelectionRange::collapsed(next)
            }
        })
        .collect()
}

// 跳转到指定 1-based 行号与可选 1-based 列号
pub fn goto_line_col(text: &str, line_1_based: usize, col_1_based: Option<usize>) -> Vec<SelectionRange> {
    // 计算行边界并钳制行索引
    let bounds = compute_line_bounds(text);
    let target_line = line_1_based
        .saturating_sub(1)
        .min(bounds.len().saturating_sub(1));
    let bound = bounds[target_line];
    // 未指定列号时停在首个非空白字符处；指定列号时按 0-based 列定位
    let offset = match col_1_based {
        Some(col) => offset_at(target_line, col.saturating_sub(1), text),
        None => bound.start + leading_indent_bytes(text, bound),
    };
    // 返回单个折叠光标
    vec![SelectionRange::collapsed(offset)]
}

// 删除当前光标/选区覆盖的所有行（Cmd+Y）
pub fn delete_lines(text: &str, selections: &[SelectionRange]) -> TextEditResult {
    // 拆分为按行存储的可变数组
    let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    let norm = normalize_selections(selections, text);
    let target_lines = unique_selected_lines(text, &norm);
    // 记录主光标原始字符列号用于删除后保持水平对齐
    let (_, primary_col) = line_and_column(norm[0].active, text);

    // 逆序删除目标行，避免索引偏移
    for &line_idx in target_lines.iter().rev() {
        if lines.len() <= 1 {
            lines[0].clear();
        } else {
            lines.remove(line_idx);
        }
    }

    // 拼接新文本并计算新光标位置
    let new_text = lines.join("\n");
    let mut removed_before = 0usize;
    let mut next_selections = Vec::with_capacity(target_lines.len());
    for orig_line in target_lines {
        let adjusted = orig_line
            .saturating_sub(removed_before)
            .min(lines.len().saturating_sub(1));
        removed_before += 1;
        next_selections.push(SelectionRange::collapsed(offset_at(
            adjusted,
            primary_col,
            &new_text,
        )));
    }
    // 归一化选区并返回编辑结果
    let final_sels = normalize_selections(&next_selections, &new_text);
    TextEditResult {
        text: new_text,
        selections: final_sels,
    }
}

// 按 IDEA 惯例提取剪贴板文本：有非空选区时按选区顺序以换行拼接；
// 全部光标折叠时按行号升序去重复制整行，每行带末尾换行，空文档得到空串
pub fn extract_clipboard_text(text: &str, selections: &[SelectionRange]) -> String {
    // 先规范化选区以保证排序与边界一致
    let norm = normalize_selections(selections, text);
    let parts: Vec<String> = norm
        .iter()
        .filter(|s| !s.is_collapsed())
        .map(|s| {
            let r = s.ordered();
            text[r.start..r.end].to_owned()
        })
        .collect();
    // 存在非空选区时保持原有选区级复制行为
    if !parts.is_empty() {
        return parts.join("\n");
    }
    // 完全空文档没有可复制的行内容
    if text.is_empty() {
        return String::new();
    }
    // 无选区时按行号升序去重提取整行，并补末尾换行
    let bounds = compute_line_bounds(text);
    let rows: Vec<&str> = unique_selected_lines(text, &norm)
        .iter()
        .filter_map(|line| bounds.get(*line).map(|b| &text[b.start..b.end]))
        .collect();
    format!("{}\n", rows.join("\n"))
}

// 剪切与复制共用剪贴板文本：全部折叠时删整行，有选区时只删非空区间
pub fn cut_to_clipboard(text: &str, selections: &[SelectionRange]) -> (String, TextEditResult) {
    // 先按复制规则得到剪贴板内容
    let clipboard = extract_clipboard_text(text, selections);
    let norm = normalize_selections(selections, text);
    // 无选区时复用整行删除，保留原列并进入撤销栈
    if norm.iter().all(|s| s.is_collapsed()) {
        return (clipboard, delete_lines(text, &norm));
    }
    // 有选区时顺序拼接保留片段，折叠光标仅随前面的删除左移
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0usize;
    let mut next = Vec::with_capacity(norm.len());
    for sel in norm {
        let r = sel.ordered();
        let start = r.start.max(cursor);
        out.push_str(&text[cursor..start]);
        next.push(SelectionRange::collapsed(out.len()));
        cursor = cursor.max(r.end);
    }
    out.push_str(&text[cursor..]);
    let final_sels = normalize_selections(&next, &out);
    (
        clipboard,
        TextEditResult {
            text: out,
            selections: final_sels,
        },
    )
}

// 复制当前光标所在行到下一行（Cmd+D）
pub fn duplicate_lines(text: &str, selections: &[SelectionRange]) -> TextEditResult {
    // 拆分为行列表
    let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    let norm = normalize_selections(selections, text);
    let target_lines = unique_selected_lines(text, &norm);
    let mut inserted = 0usize;
    let mut next_carets: Vec<(usize, usize)> = Vec::with_capacity(target_lines.len());

    // 依次在每条目标行下方插入副本，并记录光标应落到副本同列
    for orig_line in target_lines {
        let cur_idx = orig_line + inserted;
        let col = norm
            .iter()
            .find(|sel| line_and_column(sel.active, text).0 == orig_line)
            .map_or(0, |sel| line_and_column(sel.active, text).1);
        let cloned = lines[cur_idx].clone();
        lines.insert(cur_idx + 1, cloned);
        inserted += 1;
        next_carets.push((cur_idx + 1, col));
    }

    // 重建文本与新光标
    let new_text = lines.join("\n");
    let raw_sels: Vec<SelectionRange> = next_carets
        .into_iter()
        .map(|(line, col)| SelectionRange::collapsed(offset_at(line, col, &new_text)))
        .collect();
    let final_sels = normalize_selections(&raw_sels, &new_text);
    TextEditResult {
        text: new_text,
        selections: final_sels,
    }
}

// 在光标处折行但光标留在原折断点不动（Cmd+Enter）
pub fn split_lines(text: &str, selections: &[SelectionRange]) -> TextEditResult {
    // 归一化所有光标并预计算行边界
    let norm = normalize_selections(selections, text);
    let bounds = compute_line_bounds(text);
    let mut result_text = String::with_capacity(text.len() + norm.len() * 8);
    let mut cursor_pos = 0usize;
    let mut new_carets = Vec::with_capacity(norm.len());

    // 逐个光标插入换行与继承缩进，同时将光标记录在插入点之前
    for sel in norm {
        let range = sel.ordered();
        let (line, _) = line_and_column(range.start, text);
        let bound = bounds[line];
        let indent_len = leading_indent_bytes(text, bound);
        let indent = &text[bound.start..bound.start + indent_len];
        result_text.push_str(&text[cursor_pos..range.start]);
        new_carets.push(SelectionRange::collapsed(result_text.len()));
        result_text.push('\n');
        result_text.push_str(indent);
        cursor_pos = range.end;
    }
    // 追加剩余尾部文本
    result_text.push_str(&text[cursor_pos..]);
    let final_sels = normalize_selections(&new_carets, &result_text);
    TextEditResult {
        text: result_text,
        selections: final_sels,
    }
}

// 合并相邻两行（Shift+Cmd+J）
pub fn join_lines(text: &str, selections: &[SelectionRange]) -> TextEditResult {
    // 拆分全部行
    let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    let target_lines = unique_selected_lines(text, selections);
    let mut new_carets: Vec<(usize, usize)> = Vec::with_capacity(target_lines.len());
    let mut merged_count = 0usize;

    // 对选中的每行尝试与下一行拼接并去除多余首尾空白
    for orig_line in target_lines {
        let idx = orig_line.saturating_sub(merged_count);
        if idx + 1 >= lines.len() {
            let safe_idx = idx.min(lines.len().saturating_sub(1));
            new_carets.push((safe_idx, lines[safe_idx].chars().count()));
            continue;
        }
        let first = lines[idx].trim_end().to_owned();
        let second = lines[idx + 1].trim_start().to_owned();
        let sep = if !first.is_empty() && !second.is_empty() {
            " "
        } else {
            ""
        };
        let caret_col = first.chars().count();
        lines[idx] = format!("{first}{sep}{second}");
        lines.remove(idx + 1);
        merged_count += 1;
        new_carets.push((idx, caret_col));
    }

    // 合并文本并映射光标位置
    let new_text = lines.join("\n");
    let raw_sels: Vec<SelectionRange> = new_carets
        .into_iter()
        .map(|(line, col)| SelectionRange::collapsed(offset_at(line, col, &new_text)))
        .collect();
    let final_sels = normalize_selections(&raw_sels, &new_text);
    TextEditResult {
        text: new_text,
        selections: final_sels,
    }
}

// 提取指定行首的空白缩进字符串
fn extract_line_indent(line: &str) -> String {
    // 收集行首连续空格和制表符
    line.chars()
        .take_while(|ch| *ch == ' ' || *ch == '\t')
        .collect()
}

// 在当前行下方插入新行并自动继承缩进（Shift+Enter）
pub fn insert_line_below(text: &str, selections: &[SelectionRange]) -> TextEditResult {
    // 拆分文本为行列表
    let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    let target_lines = unique_selected_lines(text, selections);
    let mut inserted = 0usize;
    let mut next_carets = Vec::with_capacity(target_lines.len());

    // 在每个目标行后插入带相同缩进的新行
    for orig_line in target_lines {
        let idx = orig_line + inserted;
        let indent = extract_line_indent(&lines[idx]);
        let col = indent.chars().count();
        lines.insert(idx + 1, indent);
        inserted += 1;
        next_carets.push((idx + 1, col));
    }

    // 拼接全文并返回更新后的光标
    let new_text = lines.join("\n");
    let raw_sels: Vec<SelectionRange> = next_carets
        .into_iter()
        .map(|(line, col)| SelectionRange::collapsed(offset_at(line, col, &new_text)))
        .collect();
    let final_sels = normalize_selections(&raw_sels, &new_text);
    TextEditResult {
        text: new_text,
        selections: final_sels,
    }
}

// 在当前行上方插入新行并自动继承缩进（Shift+Cmd+Enter）
pub fn insert_line_above(text: &str, selections: &[SelectionRange]) -> TextEditResult {
    // 拆分文本为行列表
    let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    let target_lines = unique_selected_lines(text, selections);
    let mut inserted = 0usize;
    let mut next_carets = Vec::with_capacity(target_lines.len());

    // 在每个目标行前插入带相同缩进的新行
    for orig_line in target_lines {
        let idx = orig_line + inserted;
        let indent = extract_line_indent(&lines[idx]);
        let col = indent.chars().count();
        lines.insert(idx, indent);
        inserted += 1;
        next_carets.push((idx, col));
    }

    // 拼接全文并返回更新后的光标
    let new_text = lines.join("\n");
    let raw_sels: Vec<SelectionRange> = next_carets
        .into_iter()
        .map(|(line, col)| SelectionRange::collapsed(offset_at(line, col, &new_text)))
        .collect();
    let final_sels = normalize_selections(&raw_sels, &new_text);
    TextEditResult {
        text: new_text,
        selections: final_sels,
    }
}

// 上下移动当前行或选中块（Alt+Up / Alt+Down）
pub fn move_lines(up: bool, text: &str, selections: &[SelectionRange]) -> TextEditResult {
    // 拆分行并归一化选区
    let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    let norm = normalize_selections(selections, text);
    if lines.len() <= 1 {
        return TextEditResult {
            text: text.to_owned(),
            selections: norm,
        };
    }

    // 计算覆盖起止行并校验边界
    let selected_lines = unique_selected_lines(text, &norm);
    let start_line = selected_lines[0];
    let end_line = selected_lines[selected_lines.len() - 1];
    let delta: isize;

    if up {
        // 已在首行时保持不变
        if start_line == 0 {
            return TextEditResult {
                text: text.to_owned(),
                selections: norm,
            };
        }
        // 将选中块与上一行交换位置
        let moving: Vec<String> = lines.drain(start_line..=end_line).collect();
        for (i, line) in moving.into_iter().enumerate() {
            lines.insert(start_line - 1 + i, line);
        }
        delta = -1;
    } else {
        // 已在末行时保持不变
        if end_line + 1 >= lines.len() {
            return TextEditResult {
                text: text.to_owned(),
                selections: norm,
            };
        }
        // 将选中块与下一行交换位置
        let moving: Vec<String> = lines.drain(start_line..=end_line).collect();
        for (i, line) in moving.into_iter().enumerate() {
            lines.insert(start_line + 1 + i, line);
        }
        delta = 1;
    }

    // 拼接新文本并同步平移每个选区的锚点与活动端
    let new_text = lines.join("\n");
    let raw_sels: Vec<SelectionRange> = norm
        .into_iter()
        .map(|sel| {
            let (a_line, a_col) = line_and_column(sel.anchor, text);
            let (f_line, f_col) = line_and_column(sel.active, text);
            let next_a_line = (a_line as isize + delta).max(0) as usize;
            let next_f_line = (f_line as isize + delta).max(0) as usize;
            SelectionRange {
                anchor: offset_at(next_a_line, a_col, &new_text),
                active: offset_at(next_f_line, f_col, &new_text),
            }
        })
        .collect();
    let final_sels = normalize_selections(&raw_sels, &new_text);
    TextEditResult {
        text: new_text,
        selections: final_sels,
    }
}

// 行注释偏移调节元信息
#[derive(Clone, Copy)]
struct CommentLineAdjust {
    // 变化发生的列门槛（字符列）
    col_threshold: usize,
    // 字符列偏移增减量
    delta: isize,
}

// 切换行注释（Cmd+/）：支持对齐最小缩进批量加/去注释并同步保留光标列
pub fn toggle_line_comments(
    text: &str,
    selections: &[SelectionRange],
    comment_prefix: Option<&str>,
) -> TextEditResult {
    // 无注释前缀（如纯文本或 Markdown）直接原样返回
    let norm = normalize_selections(selections, text);
    let Some(prefix) = comment_prefix else {
        return TextEditResult {
            text: text.to_owned(),
            selections: norm,
        };
    };

    // 收集目标行及非空检测行
    let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    let target_lines = unique_selected_lines(text, &norm);
    let non_empty: Vec<usize> = target_lines
        .iter()
        .copied()
        .filter(|&idx| !lines[idx].trim().is_empty())
        .collect();
    let check_lines = if non_empty.is_empty() {
        &target_lines
    } else {
        &non_empty
    };
    let marker_with_space = format!("{prefix} ");
    let all_commented = check_lines
        .iter()
        .all(|&idx| lines[idx].trim_start().starts_with(prefix));

    // 记录每行的列偏移变化
    let mut adjustments: HashMap<usize, CommentLineAdjust> = HashMap::new();

    if all_commented {
        // 全部已注释则逐行移除注释前缀及其后随的单个空格
        for &idx in check_lines {
            let line = &lines[idx];
            let indent_bytes = line.len() - line.trim_start().len();
            let indent_cols = line[..indent_bytes].chars().count();
            let rest = &line[indent_bytes..];
            let remove_bytes = if rest.starts_with(&marker_with_space) {
                marker_with_space.len()
            } else {
                prefix.len()
            };
            let remove_cols = rest[..remove_bytes].chars().count();
            lines[idx] = format!("{}{}", &line[..indent_bytes], &line[indent_bytes + remove_bytes..]);
            adjustments.insert(
                idx,
                CommentLineAdjust {
                    col_threshold: indent_cols,
                    delta: -(remove_cols as isize),
                },
            );
        }
    } else {
        // 否则先求最小缩进位置，再在统一列插入注释标记
        let min_indent_cols = check_lines
            .iter()
            .map(|&idx| {
                let line = &lines[idx];
                let indent_bytes = line.len() - line.trim_start().len();
                line[..indent_bytes].chars().count()
            })
            .min()
            .unwrap_or(0);
        let marker_cols = marker_with_space.chars().count();

        for &idx in &target_lines {
            let line = &lines[idx];
            let line_cols = line.chars().count();
            let insert_byte = line
                .char_indices()
                .nth(min_indent_cols)
                .map_or(line.len(), |(b, _)| b);
            let pad_cols = min_indent_cols.saturating_sub(line_cols);
            let pad = " ".repeat(pad_cols);
            lines[idx] = format!(
                "{}{}{}{}",
                &line[..insert_byte],
                pad,
                marker_with_space,
                &line[insert_byte..]
            );
            adjustments.insert(
                idx,
                CommentLineAdjust {
                    col_threshold: min_indent_cols,
                    delta: (pad_cols + marker_cols) as isize,
                },
            );
        }
    }

    // 重建文本并校正每个选区的锚点和活动端位置
    let new_text = lines.join("\n");
    let adjust_offset = |orig_offset: usize| -> usize {
        let (line, col) = line_and_column(orig_offset, text);
        let Some(adj) = adjustments.get(&line) else {
            return offset_at(line, col, &new_text);
        };
        let next_col = if adj.delta > 0 {
            if col >= adj.col_threshold {
                col + adj.delta as usize
            } else {
                col
            }
        } else if col > adj.col_threshold {
            let shrink = (-adj.delta) as usize;
            col.saturating_sub(shrink).max(adj.col_threshold)
        } else {
            col
        };
        offset_at(line, next_col, &new_text)
    };

    let raw_sels: Vec<SelectionRange> = norm
        .into_iter()
        .map(|sel| SelectionRange {
            anchor: adjust_offset(sel.anchor),
            active: adjust_offset(sel.active),
        })
        .collect();
    let final_sels = normalize_selections(&raw_sels, &new_text);
    TextEditResult {
        text: new_text,
        selections: final_sels,
    }
}

// 可逆列扩展/收缩多光标（Ctrl+Shift+Up / Ctrl+Shift+Down）
pub fn update_column_carets(
    down: bool,
    text: &str,
    current_selections: &[SelectionRange],
    anchor_state: Option<ColumnCaretAnchor>,
) -> (Vec<SelectionRange>, ColumnCaretAnchor) {
    // 获取所有行边界与当前主光标行列
    let bounds = compute_line_bounds(text);
    let primary = current_selections
        .first()
        .copied()
        .unwrap_or_else(|| SelectionRange::collapsed(0));
    let (primary_line, primary_col) = line_and_column(primary.active, text);

    // 若尚未进入列扩展会话，则以主光标所在行和列初始化记忆锚点
    let base = anchor_state.unwrap_or(ColumnCaretAnchor {
        anchor_line: primary_line,
        head_line: primary_line,
        target_column: primary_col,
    });

    // 移动前沿行号：向下或向上步进一行，穿过 anchor_line 时即自动收缩
    let next_head_line = if down {
        (base.head_line + 1).min(bounds.len().saturating_sub(1))
    } else {
        base.head_line.saturating_sub(1)
    };

    // 按起止行区间重建每一行的光标，短行自动夹紧但不丢失 target_column
    let lower = base.anchor_line.min(next_head_line);
    let upper = base.anchor_line.max(next_head_line);
    let mut selections = Vec::with_capacity(upper - lower + 1);
    for line_idx in lower..=upper {
        selections.push(SelectionRange::collapsed(offset_at(
            line_idx,
            base.target_column,
            text,
        )));
    }

    // 返回新的多光标集合及更新后的记忆锚点
    (
        selections,
        ColumnCaretAnchor {
            anchor_line: base.anchor_line,
            head_line: next_head_line,
            target_column: base.target_column,
        },
    )
}

// 选中下一个相同词/文本匹配（Ctrl+G）
pub fn select_next_occurrence(text: &str, selections: &[SelectionRange]) -> Vec<SelectionRange> {
    // 先归一化现有选区
    let norm = normalize_selections(selections, text);
    let first = norm[0];
    let first_r = first.ordered();

    // 单折叠光标首次触发时先选中所在单词
    if norm.len() == 1 && first_r.is_empty() {
        if let Some(word) = word_range_at(first_r.start, text) {
            return vec![SelectionRange {
                anchor: word.start,
                active: word.end,
            }];
        }
        return norm;
    }

    // 提取首个非空选区作为匹配种子词
    let Some(seed) = norm.iter().find(|s| !s.is_collapsed()) else {
        return norm;
    };
    let seed_r = seed.ordered();
    let needle = &text[seed_r.start..seed_r.end];
    if needle.is_empty() {
        return norm;
    }

    // 搜索全部匹配范围
    let matches = search_ranges(needle, text);
    if matches.is_empty() {
        return norm;
    }

    // 记录已选中的范围集合，避免重复加入
    let existing: HashSet<(usize, usize)> = norm
        .iter()
        .map(|s| {
            let r = s.ordered();
            (r.start, r.end)
        })
        .collect();

    // 按环形顺序从最后一个选区之后开始寻找下一个尚未选中的匹配
    let last_end = norm.last().map_or(0, |s| s.ordered().end);
    let next_match = matches
        .iter()
        .filter(|m| m.start >= last_end)
        .chain(matches.iter().filter(|m| m.start < last_end))
        .find(|m| !existing.contains(&(m.start, m.end)))
        .copied();

    // 若存在新匹配则追加为新的选区并归一化
    if let Some(m) = next_match {
        let mut expanded = norm;
        expanded.push(SelectionRange {
            anchor: m.start,
            active: m.end,
        });
        normalize_selections(&expanded, text)
    } else {
        norm
    }
}

// 选中全文全部匹配项（Ctrl+Cmd+G）
pub fn select_all_occurrences(text: &str, selections: &[SelectionRange]) -> Vec<SelectionRange> {
    // 取主选区文本或当前单词作为查找关键词
    let norm = normalize_selections(selections, text);
    let primary = norm[0];
    let ordered = primary.ordered();
    let needle = if !ordered.is_empty() {
        &text[ordered.start..ordered.end]
    } else if let Some(word) = word_range_at(ordered.start, text) {
        &text[word.start..word.end]
    } else {
        return norm;
    };
    if needle.is_empty() {
        return norm;
    }
    // 搜索全部匹配并转换为多选区
    let matches = search_ranges(needle, text);
    if matches.is_empty() {
        return norm;
    }
    let next: Vec<SelectionRange> = matches
        .into_iter()
        .map(|m| SelectionRange {
            anchor: m.start,
            active: m.end,
        })
        .collect();
    normalize_selections(&next, text)
}

// 判断给定字节位置是否落在非代码区间（注释、字符串、正则等）内
fn is_non_code(offset: usize, non_code_ranges: &[TextRange]) -> bool {
    // 检查是否被任意非代码范围包含
    non_code_ranges.iter().any(|r| r.contains(offset))
}

// 判断字符是否为左括号
fn is_open_bracket(ch: u8) -> bool {
    // 匹配圆括号、方括号、花括号左半边
    matches!(ch, b'(' | b'[' | b'{')
}

// 判断字符是否为右括号
fn is_close_bracket(ch: u8) -> bool {
    // 匹配圆括号、方括号、花括号右半边
    matches!(ch, b')' | b']' | b'}')
}

// 返回括号对应的配对字符
fn matching_bracket_byte(ch: u8) -> Option<u8> {
    // 一一映射开闭括号
    match ch {
        b'(' => Some(b')'),
        b'[' => Some(b']'),
        b'{' => Some(b'}'),
        b')' => Some(b'('),
        b']' => Some(b'['),
        b'}' => Some(b'{'),
        _ => None,
    }
}

// 从光标左侧向回扫描，查找最近的未闭合外层左括号偏移（跳过非代码区间）
pub fn find_enclosing_open_bracket(
    offset: usize,
    source: &str,
    non_code_ranges: &[TextRange],
) -> Option<usize> {
    // 将源码视为字节切片（括号均为单字节 ASCII）
    let bytes = source.as_bytes();
    let mut i = offset.min(bytes.len());
    // 维护回扫过程中的右括号匹配栈
    let mut close_stack: Vec<u8> = Vec::new();

    // 逆序扫描直至找到未配对的左括号
    while i > 0 {
        i -= 1;
        if is_non_code(i, non_code_ranges) {
            continue;
        }
        let ch = bytes[i];
        if is_close_bracket(ch) {
            close_stack.push(ch);
        } else if is_open_bracket(ch) {
            let expected_close = matching_bracket_byte(ch)?;
            if close_stack.last().copied() == Some(expected_close) {
                close_stack.pop();
            } else {
                return Some(i);
            }
        }
    }
    // 未找到外层左括号则返回 None
    None
}

// 查找光标位置或左侧紧邻括号对应的匹配括号字节偏移（跳过非代码区间）
pub fn find_matching_bracket_offset(
    offset: usize,
    source: &str,
    non_code_ranges: &[TextRange],
) -> Option<usize> {
    // 按“先光标右侧字符、再光标左侧字符”顺序探测括号
    let bytes = source.as_bytes();
    let candidates = [Some(offset), offset.checked_sub(1)];

    for pos_opt in candidates {
        let Some(pos) = pos_opt else {
            continue;
        };
        if pos >= bytes.len() || is_non_code(pos, non_code_ranges) {
            continue;
        }
        let ch = bytes[pos];
        let Some(target) = matching_bracket_byte(ch) else {
            continue;
        };
        let step: isize = if is_open_bracket(ch) { 1 } else { -1 };
        let mut depth = 0usize;
        let mut idx = pos as isize + step;

        // 沿对应方向匹配嵌套深度
        while idx >= 0 && (idx as usize) < bytes.len() {
            let uidx = idx as usize;
            if !is_non_code(uidx, non_code_ranges) {
                let cur = bytes[uidx];
                if cur == ch {
                    depth += 1;
                } else if cur == target {
                    if depth == 0 {
                        return Some(uidx);
                    }
                    depth -= 1;
                }
            }
            idx += step;
        }
    }
    // 无匹配括号返回 None
    None
}

// 返回用于编辑器高亮的成对括号坐标 (open_offset, close_offset)
pub fn find_matching_bracket_pair(
    offset: usize,
    source: &str,
    non_code_ranges: &[TextRange],
) -> Option<(usize, usize)> {
    // 探测光标相邻括号并找出对应另一侧位置
    let bytes = source.as_bytes();
    for pos in [Some(offset), offset.checked_sub(1)].into_iter().flatten() {
        if pos < bytes.len() && !is_non_code(pos, non_code_ranges) && matching_bracket_byte(bytes[pos]).is_some() {
            if let Some(mate) = find_matching_bracket_offset(pos, source, non_code_ranges) {
                return Some((pos.min(mate), pos.max(mate)));
            }
        }
    }
    // 未命中任何括号对返回 None
    None
}

// 收集全文中所有合法配对括号的内外范围，供扩大选区层级使用
pub fn collect_bracket_pair_ranges(source: &str, non_code_ranges: &[TextRange]) -> Vec<TextRange> {
    // 用栈匹配全部有效括号对
    let bytes = source.as_bytes();
    let mut ranges = Vec::new();
    let mut stack: Vec<(u8, usize)> = Vec::new();

    for (i, &ch) in bytes.iter().enumerate() {
        if is_non_code(i, non_code_ranges) {
            continue;
        }
        if is_open_bracket(ch) {
            stack.push((ch, i));
        } else if is_close_bracket(ch) {
            let expected = matching_bracket_byte(ch).unwrap_or(0);
            if let Some(pos) = stack.iter().rposition(|&(open_ch, _)| open_ch == expected) {
                let (_, open_start) = stack[pos];
                stack.truncate(pos);
                // 同时收录含括号外框与不含括号内核两个层级
                ranges.push(TextRange::new(open_start, i + 1));
                if i > open_start + 1 {
                    ranges.push(TextRange::new(open_start + 1, i));
                }
            }
        }
    }
    // 返回收集到的括号范围
    ranges
}

// 判断某行级范围是否与任意 AST 节点或配对括号区间存在跨边界部分重叠
fn line_crosses_syntax_boundary(line: TextRange, syntax_ranges: &[TextRange]) -> bool {
    // 任意结构块跨过行首或行尾边界即认为该行级候选会破坏语法块完整性
    syntax_ranges.iter().any(|r| {
        let s = r.start;
        let e = r.end;
        (s >= line.start && s < line.end && e > line.end)
            || (s < line.start && e > line.start && e <= line.end)
    })
}

// 收集纯文本层次结构范围（区分行级候选与词/段落/全文候选，便于在 AST 下过滤跨块半截行）
fn collect_text_hierarchy_parts(
    text: &str,
    selection: SelectionRange,
) -> (Vec<TextRange>, Vec<TextRange>) {
    // 分别收集非行级候选（词/段落/全文）与行级候选（去缩进行/整行）
    let mut non_line_candidates = Vec::new();
    let mut line_candidates = Vec::new();
    let ordered = selection.ordered();
    // 1. 光标所在单词
    if let Some(word) = word_range_at(ordered.start, text) {
        non_line_candidates.push(word);
    }

    // 2. 当前行去除缩进内容及完整当前行
    let bounds = compute_line_bounds(text);
    let (line, _) = line_and_column(ordered.start, text);
    if let Some(&line_bound) = bounds.get(line) {
        let trimmed_start = line_bound.start + leading_indent_bytes(text, line_bound);
        if trimmed_start < line_bound.end {
            line_candidates.push(TextRange::new(trimmed_start, line_bound.end));
        }
        line_candidates.push(line_bound);
    }

    // 3. 以空行分隔的连续非空段落
    let mut para_start = line;
    while para_start > 0 {
        let b = bounds[para_start - 1];
        if !text[b.start..b.end].trim().is_empty() {
            para_start -= 1;
        } else {
            break;
        }
    }
    let mut para_end = line;
    while para_end + 1 < bounds.len() {
        let b = bounds[para_end + 1];
        if !text[b.start..b.end].trim().is_empty() {
            para_end += 1;
        } else {
            break;
        }
    }
    if para_end >= para_start {
        non_line_candidates.push(TextRange::new(bounds[para_start].start, bounds[para_end].end));
    }

    // 4. 全文范围
    if !text.is_empty() {
        non_line_candidates.push(TextRange::new(0, text.len()));
    }
    // 返回拆分后的两组候选
    (non_line_candidates, line_candidates)
}

// 综合文本层级、括号内外层与 Tree-sitter AST 作用域计算最小严格扩大选区（Cmd+E）
pub fn compute_expanded_selection(
    text: &str,
    selection: SelectionRange,
    non_code_ranges: &[TextRange],
    ast_scopes: &[TextRange],
) -> SelectionRange {
    // 收集配对括号范围并与 AST 作用域一起作为语法边界参考集合
    let ordered = selection.ordered();
    let bracket_ranges = collect_bracket_pair_ranges(text, non_code_ranges);
    let mut syntax_ranges = Vec::with_capacity(bracket_ranges.len() + ast_scopes.len());
    syntax_ranges.extend_from_slice(&bracket_ranges);
    syntax_ranges.extend_from_slice(ast_scopes);

    // 过滤掉与任意 AST 节点或括号区间发生跨边界部分重叠的行级候选
    let (mut candidates, line_candidates) = collect_text_hierarchy_parts(text, selection);
    for line_range in line_candidates {
        if !line_crosses_syntax_boundary(line_range, &syntax_ranges) {
            candidates.push(line_range);
        }
    }
    candidates.extend(syntax_ranges);

    // 筛选出完全包裹当前选区且严格更大的候选作用域
    let cur_len = ordered.len();
    let mut strictly_larger: Vec<TextRange> = candidates
        .into_iter()
        .filter(|c| {
            c.start <= ordered.start
                && c.end >= ordered.end
                && c.len() > cur_len
                && (c.start < ordered.start || c.end > ordered.end)
        })
        .collect();

    // 若已覆盖全文或没有更大作用域则保持原选区不变
    if strictly_larger.is_empty() {
        return selection;
    }
    // 取最小严格超集以实现逐级细腻扩选
    strictly_larger.sort_by_key(|c| c.len());
    let best = strictly_larger[0];
    // 保留原选区方向
    if selection.active < selection.anchor {
        SelectionRange {
            anchor: best.end,
            active: best.start,
        }
    } else {
        SelectionRange {
            anchor: best.start,
            active: best.end,
        }
    }
}

// 替换单个查找匹配并选中替换后的文本
pub fn replace_single_match(
    text: &str,
    target: TextRange,
    replacement: &str,
) -> TextEditResult {
    // 安全拼接前段、替换词与后段
    let start = clamp_char_boundary(text, target.start);
    let end = clamp_char_boundary(text, target.end);
    let mut new_text = String::with_capacity(text.len() + replacement.len());
    new_text.push_str(&text[..start]);
    new_text.push_str(replacement);
    new_text.push_str(&text[end..]);
    // 选中替换后的新文本范围
    let new_end = start + replacement.len();
    TextEditResult {
        text: new_text,
        selections: vec![SelectionRange {
            anchor: start,
            active: new_end,
        }],
    }
}

// 替换全部查找匹配，并将光标停在最后一个替换位置或文本末尾
pub fn replace_all_matches(
    text: &str,
    query: &str,
    replacement: &str,
) -> (TextEditResult, usize) {
    // 收集所有匹配区间
    let matches = search_ranges(query, text);
    if matches.is_empty() {
        return (
            TextEditResult {
                text: text.to_owned(),
                selections: vec![SelectionRange::collapsed(0)],
            },
            0,
        );
    }
    // 顺序构造替换后字符串
    let count = matches.len();
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0usize;
    let mut last_end = 0usize;
    for m in matches {
        out.push_str(&text[cursor..m.start]);
        out.push_str(replacement);
        last_end = out.len();
        cursor = m.end;
    }
    out.push_str(&text[cursor..]);
    (
        TextEditResult {
            text: out,
            selections: vec![SelectionRange::collapsed(last_end)],
        },
        count,
    )
}
