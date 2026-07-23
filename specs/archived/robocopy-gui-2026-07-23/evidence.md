# Acceptance Evidence — RoboCopyGUI

## Acceptance Checklist

- [x] AC1: 用户可通过 GUI 选择源目录和目标目录
  Evidence: 两个路径输入框 + 浏览按钮（调用 `@tauri-apps/plugin-dialog` 的 `open({ directory: true })`），支持手动输入路径和系统对话框两种方式
  审查: ✅ 通过

- [x] AC2: 用户可勾选常用 robocopy 参数
  Evidence: 模式选择（复制/E、镜像/MIR、移动文件/MOV、移动全部/MOVE）以 radio button 交互；6 个复选框参数（COPYALL、PURGE、A-:R、ZB、TEE、NP）；2 个数值参数（重试次数 /R、重试间隔 /W）
  审查: ✅ 通过

- [x] AC3: GUI 实时显示即将执行的完整 robocopy 命令行
  Evidence: `commandLine` computed 属性随参数变化实时构建命令字符串，在"命令预览"区域的 `<pre>` 中展示，路径自动加引号包裹
  审查: ✅ 通过

- [x] AC4: 点击"执行"后调用 robocopy.exe 并显示实时输出日志
  Evidence: `execute()` 通过 `@tauri-apps/plugin-shell` 的 `Command.create("robocopy", args).execute()` 调用；stdout/stderr 通过事件监听器逐行推送到日志面板，自动滚动到底部
  审查: ✅ 通过（修复: 删除了 `result.stdout/result.stderr` 的重复追加，subagent 审查发现的 bug）

- [x] AC5: 执行完成后显示统计摘要
  Evidence: 退出码映射为可读标签（0=无文件复制, 1=复制成功, 2-7=有额外/不匹配, 8=部分失败, 16+=严重错误），按严重程度着色（绿/橙/红）
  审查: ✅ 通过

- [x] AC6: 界面极简扁平风格，纯 SVG 图标，对齐严格
  Evidence: 内联纯 SVG 图标（header 文件夹+勾、浏览按钮文件夹、执行按钮播放三角）；极简配色（#4361ee 主色）；4px 网格感布局；无冗余装饰
  审查: ✅ 通过

## Boundary Conditions 覆盖

| 边界条件 | 状态 | 说明 |
|----------|------|------|
| robocopy.exe 不在 PATH | ✅ 已覆盖 | try-catch 捕获错误，`[错误]` 前缀显示到日志面板 |
| 源目录不存在 | ✅ 已覆盖 | robocopy 自身报错，输出到日志 |
| 路径含空格 | ✅ 已覆盖 | Tauri shell 插件传 args 数组绕过 shell 解析，无需手动引号 |
| 源路径 = 目标路径 | ✅ 已覆盖 | 前端 `execute()` 入口处显式校验并阻止执行 |
| 执行中防重入 | ✅ 已覆盖 | `running` ref 锁 + 按钮 disabled 双重防护 |
| 长路径 (>260 字符) | ⏳ 原生依赖 | robocopy 自身有长路径支持，当前不做额外处理 |

## 对抗式审查

**审查人：** subagent（两轮：acceptance + boundary）

**审查发现及修复：**

### 问题 1：日志输出重复（已修复）
- **发现：** `execute()` 同时使用事件监听器逐行追加和 `result.stdout/result.stderr` 整体追加，导致每行日志出现两次
- **修复：** 删除了 `execute()` 完成后对 `result.stdout` 和 `result.stderr` 的追加，仅通过事件监听器处理
- **文件：** `src/App.vue` — `execute()` 函数

### 问题 2：缺少源=目标路径校验（已修复）
- **发现：** 用户可能将源和目标填为同一路径，robocopy 虽然会报错但已经开始扫描，体验生硬
- **修复：** 在 `execute()` 入口处增加 `srcDir === dstDir` 的前端校验，立即阻止并提示
- **文件：** `src/App.vue` — `execute()` 函数

### 其他检查点全部通过
- 调用链路完整，无断裂风险
- 权限配置为最小必要：仅允许 robocopy 命令
- TypeScript 配置正确，类型检查通过
- 极端情况处理到位
