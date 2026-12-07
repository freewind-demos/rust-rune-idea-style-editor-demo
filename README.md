## 简介

这是一个使用 Rust、Rune (`rune` / `rune-kit`) 与 `tree-sitter` 从零构建的 JetBrains IDEA 风格桌面代码编辑器 Demo，演示 35 条完整快捷键状态机、多光标与可逆列扩展、AST 作用域扩缩选区、大纲提取、能力驱动快捷键裁剪以及右侧就地单键实时录制面板。

## 快速开始

### 环境要求

- macOS（支持 Metal/wgpu 窗口渲染）
- Rust 工具链（`cargo` / `rustc`）

### 运行

```bash
# 运行单元测试（覆盖行编辑、可逆多光标、AST 扩缩选区、大纲、格式化与能力裁剪）
cargo test

# 构建发布版本并启动桌面 GUI
cargo build --release
./target/release/rust-rune-idea-style-editor-demo
```

## 注意事项

- 项目启用了 `rune` 仓库同一 `rev` 的 `[patch.crates-io]` 补丁表以保证 `winit`、`wgpu-hal`、`parley_engine` 等底层依赖版本对齐。
- 本 Demo 聚焦于编辑器行为与多语言语义裁剪演示：支持 TypeScript、Rust、Python、Go、Markdown 与 Plain Text 六种模式，其中切换至 Plain Text 会自动禁用注释、大纲、AST 与格式化快捷键拦截，并退化为纯文本层级扩选。
- 默认快捷键遵循 macOS 习惯：`⌘G` 为跳转到指定行、`⌃G` 为选中下一个匹配、`⌃⌘G` 为选中全部匹配、`⌘E / ⇧⌘E` 为 AST 扩缩选区、`⌘[ / ⇧⌘[ / ⌘]` 为括号跳转栈、`⌘F12` 与 `⌃↑ / ⌃↓` 为大纲弹窗与条目跳转。
- 自定义快捷键配置直接持久化在当前仓库根目录的 `keymap.json` 中（程序优先从当前目录向上查找 `Cargo.toml` 定位仓库根目录，兜底回退到 `CARGO_MANIFEST_DIR`，不写入 `~/.config` 等全局目录）。

## 教程

### 1. 关键概念、背景

传统的编辑器快捷键实现往往散落在各个输入框事件回调里，导致多光标偏移错位、括号跳转被注释或字符串里的假括号干扰、不同语言能力缺乏统一裁剪机制。

本 Demo 将编辑器交互抽象为三个解耦层：

1. 纯函数文档与多光标演算层：所有位置均以 UTF-8 字节偏移与字符列进行无副作用运算，保证多选区归一化、可逆列扩展锚点（跨短行保留目标列）、Smart Home 往返切换与行编辑行为完全可预测且可单元测试。
2. Tree-sitter 语言语义分析层：通过 `tree-sitter` 解析具体语法树（CST），统一向编辑引擎提供非代码区间（注释与字符串）、AST 作用域链、光标所在节点名称、结构大纲条目与安全缩进格式化。
3. Rune 桌面渲染与物理拦截层：借助 `App::on_key_capture` 与 `Tx::physical_key()` 在窗口级捕获物理键码（与键盘布局及 Shift 字符变形解耦），并用 `El::on_physical_input` 在右侧面板完成单键组合实时录制与冲突检测。

### 2. demo 原理

当用户按下物理快捷键时，事件流依次经过以下环节：

1. 窗口级捕获钩子 `handle_window_key_capture` 首先检查是否正处于快捷键录制态或输入法组词态（`edit.is_composing()`），二者均直接放行以不干扰录制或中文输入法选词。
2. 当存在已激活的浮层（如大纲弹窗 `Outline`、查找替换条或跳行输入条）时，无修饰 `Escape` 优先关闭浮层并将焦点还给编辑器；在大纲弹窗开启期间，上下方向键与回车键直接驱动符号列表导航。
3. 其余物理键结合修饰键交由 `match_command` 进行两阶段匹配：第一阶段在当前语言能力集合裁剪后的命令表里执行精确匹配（保证 `⇧⌘[` 优先命中“内收左括号”）；第二阶段若启用了“跳转时同时选中”修饰键（默认 `Shift`），则在剥离该修饰键后匹配支持扩选的导航命令（如 `⇧⌘←` 扩选到行首）。
4. 命中编辑类命令后，状态机通过 `TextEdit::undo_group` 将纯演算生成的新文本与多光标写回 `rune::TextEdit`，从而在支持自定义行编辑的同时保留 Rune 原生的 `⌘Z / ⇧⌘Z` 撤销重做历史栈；命中导航或选区栈命令时，则分别推进或回退 `column_caret_anchor`、`selection_history`、`bracket_history` 与 `occurrence_history`。

### 3. 关键代码解读

1. `src/types.rs` 与 `src/keymap.rs`：定义 35 条命令枚举 `CommandId`、语言能力标记 `LanguageFeature`、默认绑定声明表 `all_command_specs`、两阶段匹配器 `match_command`、冲突检测函数 `find_conflicts` 以及仓库内 `keymap.json` 读写持久化逻辑。
2. `src/editor_ops.rs`：实现全部纯函数文档与光标演算，包括 UTF-8 安全边界钳制 `clamp_char_boundary`、选区归一化 `normalize_selections`、列光标记忆 `update_column_carets`、括号跳出与配对 `find_enclosing_open_bracket` / `find_matching_bracket_offset` 以及逐级扩选 `compute_expanded_selection`。
3. `src/language.rs`：集成 `tree-sitter-typescript`、`tree-sitter-rust`、`tree-sitter-python`、`tree-sitter-go` 与 `tree-sitter-md`，负责 CST 解析、非代码区间收集 `collect_non_code_ranges`、五种语言的大纲提取 `extract_outline_items` 与保护非代码区间的格式化 `format_document`。
4. `src/state.rs` 与 `src/ui.rs`：维护 `EditorAppState` 与 Tree-sitter 解析缓存，利用 `rune_kit::CodeEditor` 渲染主编辑区并叠加查找/同词/括号高亮 `Span`，同时用 `Select`、`TextInput`、`Keybind` 与 `Dialog` 构建顶部工具栏、查找替换条、跳转行条、大纲弹窗与右侧可实时录制快捷键面板。
