# RoboCpoyGUI — RoboCopy 图形界面包装器

## Goal

为 Windows 自带的 robocopy.exe 提供一个图形用户界面，让用户通过可视化的方式配置源/目标路径和常用参数，实时构建并执行 robocopy 命令，显示执行进度和结果。

## Non-Goals

- 不替代 robocopy 本身的文件复制功能（执行层仍调用系统 robocopy.exe）
- 不实现 robocopy 的全部参数（只覆盖最常用的子集）
- 不实现文件内容预览或差异对比
- 不做跨平台支持（仅 Windows，依赖 robocopy.exe）
- 不做计划任务调度（可考虑在后续版本加入）

## Acceptance Criteria

- [ ] AC1: 用户可通过 GUI 选择源目录和目标目录
- [ ] AC2: 用户可勾选常用 robocopy 参数（镜像模式、复制子目录、重试次数等）
- [ ] AC3: GUI 实时显示即将执行的完整 robocopy 命令行
- [ ] AC4: 点击"执行"后调用 robocopy.exe 并显示实时输出日志
- [ ] AC5: 执行完成后显示统计摘要（复制的文件数、失败数、跳过数等）
- [ ] AC6: 界面极简扁平风格，纯 SVG 图标，对齐严格

## Boundary Conditions

- robocopy.exe 不存在或不在 PATH 中时给出明确提示
- 源目录不存在时阻止执行并提示
- 目标目录不存在时询问是否自动创建（对应 robocopy 的 `/CREATE` 行为）
- 包含空格的特殊路径能正确处理（引号包裹）
- 源路径等于目标路径时阻止执行
- 长路径（超过 260 字符）的处理

## Constraints

- 技术栈：Vue 3 + 纯前端（Electron / Tauri / 或 Web 包装方案待确认）
- 仅 Windows 平台（依赖 robocopy.exe）
- 调用方式：通过 Node.js child_process 或 Tauri shell API 调用系统 robocopy
- 界面风格：纯 SVG 图标、极简扁平、4px 网格对齐

## Design Decisions（待定）

核心技术选型待确认：

**确定选型：Tauri v2 + Vue 3**

理由：
- 实用优先：Tauri 通过 shell plugin 直接调用系统 robocopy.exe，无中间层损耗
- 轻便：打包后单 exe 约 5-10MB，无需 Node 运行时
- 美观：Vue 3 前端 + Tauri 原生窗口，可做纯扁平风格
- Portable：单文件可执行，U 盘即插即用

调用链路：
```
Vue GUI (用户操作) 
  → Tauri commands (invoke) 
    → Rust 层 (tauri-plugin-shell 调用 robocopy.exe) 
      → stdout/stderr 管道回流 → 前端日志展示
```
