<script setup lang="ts">
import { ref, computed, nextTick, onUnmounted } from "vue";
import { open } from "@tauri-apps/plugin-dialog";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

type RoboMode = "copy" | "mirror" | "move-files" | "move-all";

const srcDir = ref("");
const dstDir = ref("");
const mode = ref<RoboMode>("copy");
const retries = ref(3);
const retryWait = ref(1);
const copyAll = ref(false);
const purge = ref(false);
const removeReadonly = ref(false);
const restartable = ref(false);

// execution state
const running = ref(false);
const logs = ref<string[]>([]);
const exitCode = ref<number | null>(null);
const logPath = ref<string | null>(null);
const scrollRef = ref<HTMLElement | null>(null);

// enhanced UI state
const currentFile = ref("");
const currentPercent = ref(0);
const showRawLog = ref(false);

interface RoboSummary {
  dirs_total: number;
  dirs_copied: number;
  files_total: number;
  files_copied: number;
  bytes_total: string;
  speed: string;
}

const summary = ref<RoboSummary | null>(null);

interface FileEntry {
  name: string;
  size: string;
  percent: number;
}

const fileList = ref<FileEntry[]>([]);

const completedCount = computed(() =>
  fileList.value.filter((f) => f.percent >= 100).length
);

const overallPercent = computed(() => {
  const n = fileList.value.length;
  if (n === 0) return 0;
  const sum = fileList.value.reduce((a, f) => a + f.percent, 0);
  return Math.round(sum / n);
});

function parseLine(line: string) {
  // 文件行: "新文件 349681	authlib-injector-1.2.8.jar"
  const fileMatch = line.match(/^\s*新文件\s+([\d.]+)\s*([BkKmMgGtT]?)\s+(.+)$/);
  if (fileMatch) {
    const size = fileMatch[1] + ' ' + fileMatch[2];
    const name = fileMatch[3];
    currentFile.value = name;
    fileList.value.push({ name, size, percent: 0 });
  }

  // 百分比行
  const pctMatch = line.match(/^\s*(\d{1,3}(?:\.\d)?)%\s*$/);
  if (pctMatch && fileList.value.length > 0) {
    const pct = parseFloat(pctMatch[1]);
    currentPercent.value = pct;
    const last = fileList.value[fileList.value.length - 1];
    if (pct > last.percent) last.percent = pct;
  }
}

function parseSummary(lines: string[]) {
  // 从日志末尾解析统计表
  // 格式: "目录:       326       325         1         0         0         0"
  const s: RoboSummary = {
    dirs_total: 0, dirs_copied: 0,
    files_total: 0, files_copied: 0,
    bytes_total: "", speed: "",
  };
  for (let i = lines.length - 1; i >= 0; i--) {
    const l = lines[i];
    const dirs = l.match(/^\s*目录:\s+(\d+)\s+(\d+)/);
    if (dirs) { s.dirs_total = +dirs[1]; s.dirs_copied = +dirs[2]; continue; }
    const files = l.match(/^\s*文件:\s+(\d+)\s+(\d+)/);
    if (files) { s.files_total = +files[1]; s.files_copied = +files[2]; continue; }
    const bytes = l.match(/^\s*字节:\s+([\d.]+\s*[a-zA-Z]+)\s+([\d.]+\s*[a-zA-Z]+)/);
    if (bytes) { s.bytes_total = bytes[1]; continue; }
    const spd = l.match(/^\s*速度:\s+([\d.,]+\s*[\S]+)/);
    if (spd) { s.speed = spd[1]; continue; }
  }
  summary.value = s;
}

async function pickDir(label: string): Promise<string> {
  const dir = await open({
    directory: true,
    multiple: false,
    title: `选择${label}`,
  });
  return dir || "";
}

async function pickSrc() {
  const d = await pickDir("源目录");
  if (d) srcDir.value = d;
}

async function pickDst() {
  const d = await pickDir("目标目录");
  if (d) dstDir.value = d;
}

const commandLine = computed(() => {
  const parts: string[] = ["robocopy"];

  parts.push(`"${srcDir.value}"`);
  parts.push(`"${dstDir.value}"`);

  switch (mode.value) {
    case "mirror":
      parts.push("/MIR");
      break;
    case "move-files":
      parts.push("/MOV");
      break;
    case "move-all":
      parts.push("/MOVE");
      break;
    default:
      parts.push("/E");
  }

  if (copyAll.value) parts.push("/COPYALL");
  if (purge.value) parts.push("/PURGE");
  if (removeReadonly.value) parts.push("/A-:R");
  if (restartable.value) parts.push("/ZB");
  if (retries.value > 0) parts.push(`/R:${retries.value}`);
  if (retryWait.value > 0) parts.push(`/W:${retryWait.value}`);
  return parts.join(" ");
});

function buildArgs(): string[] {
  const args: string[] = [];

  args.push(srcDir.value);
  args.push(dstDir.value);

  switch (mode.value) {
    case "mirror":
      args.push("/MIR");
      break;
    case "move-files":
      args.push("/MOV");
      break;
    case "move-all":
      args.push("/MOVE");
      break;
    default:
      args.push("/E");
  }

  if (copyAll.value) args.push("/COPYALL");
  if (purge.value) args.push("/PURGE");
  if (removeReadonly.value) args.push("/A-:R");
  if (restartable.value) args.push("/ZB");
  if (retries.value > 0) { args.push("/R:" + retries.value); }
  if (retryWait.value > 0) { args.push("/W:" + retryWait.value); }
  return args;
}

function appendLog(line: string) {
  logs.value.push(line);
  nextTick(() => {
    if (scrollRef.value) {
      scrollRef.value.scrollTop = scrollRef.value.scrollHeight;
    }
  });
}

function cleanup(listeners: (() => void)[]) {
  listeners.forEach((fn) => fn());
}

async function execute() {
  if (!srcDir.value || !dstDir.value || running.value) return;

  running.value = true;
  exitCode.value = null;
  logs.value = [];

  summary.value = null;
  fileList.value = [];
  currentFile.value = "";
  currentPercent.value = 0;
  showRawLog.value = false;

  // 注册事件监听器
  const unlistenStdout = await listen<string>("robocopy-stdout", (ev) => {
    appendLog(ev.payload);
    parseLine(ev.payload);
  });
  const unlistenStderr = await listen<string>("robocopy-stderr", (ev) => {
    appendLog(ev.payload);
  });
  const unlistenLogPath = await listen<string>("robocopy-logpath", (ev) => {
    logPath.value = ev.payload;
  });

  // 退出码事件——进程结束，清理监听器
  const unlistenExit = await listen<number>("robocopy-exit", (ev) => {
    exitCode.value = ev.payload;
    parseSummary(logs.value);
    cleanup([unlistenStdout, unlistenStderr, unlistenLogPath, unlistenExit]);
    running.value = false;
  });

  try {
    if (srcDir.value === dstDir.value) {
      appendLog("[错误] 源目录和目标目录不能相同");
      exitCode.value = 16;
      cleanup([unlistenStdout, unlistenStderr, unlistenLogPath, unlistenExit]);
      running.value = false;
      return;
    }

    const args = buildArgs();
    // async command 立即返回，后台执行
    await invoke("run_robocopy", { args });
  } catch (err: unknown) {
    const msg = err instanceof Error ? err.message : String(err);
    appendLog(`[错误] ${msg}`);
    exitCode.value = -1;
    cleanup([unlistenStdout, unlistenStderr, unlistenLogPath, unlistenExit]);
    running.value = false;
  }
}

// 组件卸载时清理
onUnmounted(() => {
  // 如果执行中卸载，事件监听器会在 finally 中清理
});

function exitCodeLabel(code: number): string {
  // robocopy exit codes
  if (code === 0) return "无文件复制";
  if (code === 1) return "复制成功";
  if (code === 2) return "有额外文件";
  if (code === 3) return "复制成功 + 额外文件";
  if (code === 4) return "有文件不匹配";
  if (code === 5) return "复制成功 + 不匹配";
  if (code === 6) return "额外文件 + 不匹配";
  if (code === 7) return "复制成功 + 额外 + 不匹配";
  if (code === 8) return "部分失败";
  if (code >= 16) return "严重错误";
  return `退出码 ${code}`;
}

function exitCodeColor(code: number): string {
  if (code >= 16) return "var(--danger)";
  if (code === 8) return "#e67e22";
  return "var(--success)";
}
</script>

<template>
  <div class="container">
    <header class="header">
      <div class="header-row">
        <svg width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="var(--accent)" stroke-width="1.8"><path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"/><path d="M9 14l2 2 4-4"/></svg>
        <h1>RoboCopyGUI</h1>
      </div>
      <span class="subtitle">Robust File Copy &middot; 图形界面包装器</span>
    </header>

    <main class="main">
      <!-- 路径选择 -->
      <section class="section">
        <h2 class="section-title">路径</h2>
        <div class="path-row">
          <label class="path-label">源目录</label>
          <div class="path-input-group">
            <input
              class="path-input"
              v-model="srcDir"
              placeholder="源文件夹路径"
              spellcheck="false"
            />
            <button class="btn btn-browse" @click="pickSrc">
              <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"/></svg>
              浏览</button>
          </div>
        </div>
        <div class="path-row">
          <label class="path-label">目标目录</label>
          <div class="path-input-group">
            <input
              class="path-input"
              v-model="dstDir"
              placeholder="目标文件夹路径"
              spellcheck="false"
            />
            <button class="btn btn-browse" @click="pickDst">
              <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"/></svg>
              浏览</button>
          </div>
        </div>
      </section>

      <!-- 模式 -->
      <section class="section">
        <h2 class="section-title">模式</h2>
        <div class="mode-row">
          <label
            v-for="m in ([
              { value: 'copy', label: '复制 (/E)' },
              { value: 'mirror', label: '镜像 (/MIR)' },
              { value: 'move-files', label: '移动文件 (/MOV)' },
              { value: 'move-all', label: '移动全部 (/MOVE)' },
            ] as const)"
            :key="m.value"
            :class="['mode-btn', { active: mode === m.value }]"
          >
            <input
              type="radio"
              :value="m.value"
              v-model="mode"
              class="visually-hidden"
            />
            {{ m.label }}
          </label>
        </div>
      </section>

      <!-- 参数 -->
      <section class="section">
        <h2 class="section-title">参数</h2>
        <div class="params-grid">
          <label class="param-item">
            <input type="checkbox" v-model="copyAll" />
            <span class="param-label">复制所有属性 (/COPYALL) <span class="param-note">需管理员</span></span>
          </label>
          <label class="param-item">
            <input type="checkbox" v-model="purge" />
            <span class="param-label">清理多余文件 (/PURGE)</span>
          </label>
          <label class="param-item">
            <input type="checkbox" v-model="removeReadonly" />
            <span class="param-label">移除只读属性 (/A-:R)</span>
          </label>
          <label class="param-item">
            <input type="checkbox" v-model="restartable" />
            <span class="param-label">断点续传 (/ZB)</span>
          </label>

        </div>
        <div class="params-num-row">
          <label class="num-item">
            <span class="param-label">重试次数 (/R)</span>
            <input
              type="number"
              class="num-input"
              v-model.number="retries"
              min="0"
              max="999"
            />
          </label>
          <label class="num-item">
            <span class="param-label">重试间隔秒 (/W)</span>
            <input
              type="number"
              class="num-input"
              v-model.number="retryWait"
              min="1"
              max="60"
            />
          </label>
        </div>
      </section>

      <!-- 命令预览 -->
      <section class="section">
        <h2 class="section-title">命令预览</h2>
        <pre class="cmd-preview">{{ commandLine || '请选择源目录和目标目录' }}</pre>
      </section>

      <!-- 执行按钮 -->
      <div class="action-bar">
        <button
          class="btn btn-execute"
          :disabled="!srcDir || !dstDir || running"
          @click="execute"
        >
          <svg v-if="!running" width="16" height="16" viewBox="0 0 24 24" fill="currentColor"><polygon points="5 3 19 12 5 21 5 3"/></svg>
        <span v-if="running" class="spinner"></span>
        {{ running ? '执行中…' : '执行' }}
        </button>
      </div>

      <!-- 执行中进度 -->
      <section v-if="running" class="section progress-section">
        <h2 class="section-title">执行中</h2>

        <!-- 总体进度 -->
        <div class="progress-overall">
          <div class="progress-bar-track">
            <div class="progress-bar-fill" :style="{ width: overallPercent + '%' }"></div>
          </div>
          <div class="progress-meta">
            <span>已完成 {{ completedCount }} 个文件</span>
            <span>{{ overallPercent }}%</span>
          </div>
        </div>

        <!-- 当前文件 -->
        <div class="current-file-row" v-if="currentFile">
          <span class="cf-name">{{ currentFile }}</span>
          <span class="cf-pct">{{ currentPercent }}%</span>
          <div class="mini-bar-track">
            <div class="mini-bar-fill" :style="{ width: currentPercent + '%' }"></div>
          </div>
        </div>

        <!-- 文件列表 -->
        <div class="file-list" v-if="fileList.length">
          <div
            v-for="(f, i) in fileList.slice(-50)"
            :key="i"
            :class="['file-row', { 'file-active': i === fileList.length - 1 && running }]"
          >
            <span class="file-status">{{ f.percent >= 100 ? '✓' : '⋅' }}</span>
            <span class="file-name">{{ f.name }}</span>
            <span class="file-size">{{ f.size }}</span>
            <div class="file-bar-track">
              <div class="file-bar-fill" :style="{ width: f.percent + '%' }"></div>
            </div>
            <span class="file-pct">{{ f.percent }}%</span>
          </div>
        </div>
      </section>

      <!-- 统计面板 -->
      <section v-if="summary" class="section summary-section">
        <h2 class="section-title">复制统计</h2>
        <div class="summary-grid">
          <div class="summary-stat">
            <span class="stat-value">{{ summary.dirs_copied }}/{{ summary.dirs_total }}</span>
            <span class="stat-label">目录</span>
          </div>
          <div class="summary-stat">
            <span class="stat-value">{{ summary.files_copied }}/{{ summary.files_total }}</span>
            <span class="stat-label">文件</span>
          </div>
          <div class="summary-stat">
            <span class="stat-value">{{ summary.bytes_total }}</span>
            <span class="stat-label">总字节</span>
          </div>
          <div class="summary-stat">
            <span class="stat-value">{{ summary.speed }}</span>
            <span class="stat-label">速度</span>
          </div>
        </div>
      </section>

      <!-- 执行结果 -->
      <section v-if="exitCode !== null" class="section exit-section">
        <div class="summary-bar">
          <span :style="{ color: exitCodeColor(exitCode) }" class="exit-badge">
            {{ exitCodeLabel(exitCode) }}
          </span>
          <span class="exit-code">(退出码 {{ exitCode }})</span>
        </div>
        <div v-if="logPath" class="log-path">
          日志已保存: <code>{{ logPath }}</code>
        </div>
      </section>

      <!-- raw log（可折叠） -->
      <details v-if="logs.length" class="section raw-log-section" :open="showRawLog" @toggle="showRawLog = ($event.target as HTMLDetailsElement).open">
        <summary class="raw-log-summary">详细日志 ({{ logs.length }} 行)</summary>
        <div class="log-scroll" ref="scrollRef">
          <div
            v-for="(line, i) in logs"
            :key="i"
            :class="['log-line', {
              'log-error': line.startsWith('[错误]'),
            }]"
          >
            {{ line }}
          </div>
        </div>
      </details>
    </main>
  </div>
</template>

<style>
:root {
  --bg: #f8f9fa;
  --surface: #ffffff;
  --border: #dee2e6;
  --text: #212529;
  --text-secondary: #6c757d;
  --accent: #4361ee;
  --accent-hover: #3a56d4;
  --accent-light: #eef0ff;
  --danger: #ef233c;
  --success: #2dc653;
  --radius: 6px;
}

* {
  margin: 0;
  padding: 0;
  box-sizing: border-box;
}

body {
  font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", system-ui,
    sans-serif;
  background: var(--bg);
  color: var(--text);
  -webkit-font-smoothing: antialiased;
}

.container {
  max-width: 720px;
  margin: 0 auto;
  padding: 28px 24px;
}

.header {
  margin-bottom: 28px;
}

.header-row {
  display: flex;
  align-items: center;
  gap: 10px;
}

.header h1 {
  font-size: 20px;
  font-weight: 600;
  letter-spacing: -0.02em;
}

.subtitle {
  font-size: 13px;
  color: var(--text-secondary);
  margin-top: 2px;
}

/* sections */
.section {
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: var(--radius);
  padding: 16px 20px;
  margin-bottom: 16px;
}

.section-title {
  font-size: 12px;
  font-weight: 600;
  text-transform: uppercase;
  letter-spacing: 0.06em;
  color: var(--text-secondary);
  margin-bottom: 12px;
}

/* path */
.path-row {
  display: flex;
  align-items: center;
  gap: 12px;
  margin-bottom: 8px;
}

.path-row:last-child {
  margin-bottom: 0;
}

.path-label {
  font-size: 13px;
  color: var(--text);
  width: 64px;
  flex-shrink: 0;
}

.path-input-group {
  display: flex;
  gap: 8px;
  flex: 1;
}

.path-input {
  flex: 1;
  padding: 7px 10px;
  border: 1px solid var(--border);
  border-radius: var(--radius);
  font-size: 13px;
  background: var(--bg);
  color: var(--text);
  font-family: "Cascadia Code", "JetBrains Mono", "Fira Code", monospace;
}

.path-input:focus {
  outline: none;
  border-color: var(--accent);
  background: var(--surface);
}

/* buttons */
.btn {
  padding: 7px 14px;
  border: 1px solid var(--border);
  border-radius: var(--radius);
  font-size: 13px;
  cursor: pointer;
  background: var(--surface);
  color: var(--text);
  white-space: nowrap;
}

.btn:hover {
  border-color: var(--accent);
  color: var(--accent);
}

.btn-browse {
  min-width: 56px;
}

.btn-execute {
  background: var(--accent);
  color: #fff;
  border: none;
  padding: 10px 20px;
  font-size: 14px;
  font-weight: 500;
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.btn-execute:hover {
  background: var(--accent-hover);
}

.btn-execute:disabled {
  opacity: 0.4;
  cursor: not-allowed;
}

/* mode selector */
.mode-row {
  display: flex;
  gap: 8px;
}

.mode-btn {
  padding: 6px 14px;
  border: 1px solid var(--border);
  border-radius: var(--radius);
  font-size: 13px;
  cursor: pointer;
  user-select: none;
  color: var(--text-secondary);
}

.mode-btn:hover {
  border-color: var(--accent);
  color: var(--accent);
}

.mode-btn.active {
  background: var(--accent-light);
  border-color: var(--accent);
  color: var(--accent);
  font-weight: 500;
}

/* checkboxes */
.params-grid {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 6px 16px;
  margin-bottom: 12px;
}

.param-item {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 13px;
  cursor: pointer;
  padding: 4px 0;
}

.param-item input[type="checkbox"] {
  accent-color: var(--accent);
}

.param-label {
  color: var(--text);
}

.param-note {
  font-size: 10px;
  color: var(--text-secondary);
  background: var(--bg);
  padding: 1px 5px;
  border-radius: 3px;
  margin-left: 2px;
}

/* numeric inputs */
.params-num-row {
  display: flex;
  gap: 24px;
}

.num-item {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 13px;
}

.num-input {
  width: 64px;
  padding: 5px 8px;
  border: 1px solid var(--border);
  border-radius: var(--radius);
  font-size: 13px;
  text-align: center;
  background: var(--bg);
  color: var(--text);
}

.num-input:focus {
  outline: none;
  border-color: var(--accent);
  background: var(--surface);
}

/* preview */
.cmd-preview {
  background: var(--bg);
  border: 1px solid var(--border);
  border-radius: var(--radius);
  padding: 10px 14px;
  font-family: "Cascadia Code", "JetBrains Mono", "Fira Code", monospace;
  font-size: 12px;
  line-height: 1.5;
  color: var(--text);
  overflow-x: auto;
  white-space: pre-wrap;
  word-break: break-all;
  min-height: 36px;
}

.action-bar {
  display: flex;
  justify-content: flex-end;
  margin-top: 4px;
}

.spinner {
  display: inline-block;
  width: 14px;
  height: 14px;
  border: 2px solid rgba(255,255,255,0.3);
  border-top-color: #fff;
  border-radius: 50%;
  animation: spin 0.6s linear infinite;
}

@keyframes spin {
  to { transform: rotate(360deg); }
}

/* summary */
.summary-bar {
  display: flex;
  align-items: center;
  gap: 8px;
}

.exit-badge {
  font-size: 14px;
  font-weight: 600;
}

.exit-code {
  font-size: 12px;
  color: var(--text-secondary);
}

.log-path {
  margin-top: 8px;
  font-size: 12px;
  color: var(--text-secondary);
}

.log-path code {
  font-family: "Cascadia Code", "JetBrains Mono", "Fira Code", monospace;
  font-size: 11px;
  background: var(--bg);
  padding: 2px 6px;
  border-radius: 3px;
  word-break: break-all;
}

.progress-section {
}

.progress-overall {
  margin-bottom: 16px;
}

.progress-bar-track {
  height: 10px;
  background: var(--bg);
  border-radius: 5px;
  overflow: hidden;
  margin-bottom: 4px;
}

.progress-bar-fill {
  height: 100%;
  background: var(--accent);
  border-radius: 5px;
  transition: width 0.4s ease;
}

.progress-meta {
  display: flex;
  justify-content: space-between;
  font-size: 12px;
  color: var(--text-secondary);
}

.current-file-row {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-bottom: 12px;
  padding: 8px 10px;
  background: var(--accent-light);
  border-radius: var(--radius);
}

.cf-name {
  flex: 1;
  font-size: 13px;
  font-family: "Cascadia Code", "JetBrains Mono", "Fira Code", monospace;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.cf-pct {
  font-size: 12px;
  font-weight: 600;
  color: var(--accent);
  width: 3em;
  text-align: right;
}

.mini-bar-track {
  width: 60px;
  height: 6px;
  background: var(--bg);
  border-radius: 3px;
  overflow: hidden;
}

.mini-bar-fill {
  height: 100%;
  background: var(--accent);
  border-radius: 3px;
  transition: width 0.3s ease;
}

.file-list {
  max-height: 280px;
  overflow-y: auto;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.file-row {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 3px 6px;
  border-radius: 4px;
  font-size: 12px;
}

.file-row:hover {
  background: var(--bg);
}

.file-active {
  background: var(--accent-light);
}

.file-status {
  width: 12px;
  color: var(--success);
  font-weight: 700;
}

.file-name {
  flex: 1;
  font-family: "Cascadia Code", "JetBrains Mono", "Fira Code", monospace;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.file-size {
  width: 7ch;
  color: var(--text-secondary);
  text-align: right;
}

.file-bar-track {
  width: 48px;
  height: 4px;
  background: var(--bg);
  border-radius: 2px;
  overflow: hidden;
  flex-shrink: 0;
}

.file-bar-fill {
  height: 100%;
  background: var(--accent);
  border-radius: 2px;
  transition: width 0.3s ease;
}

.file-pct {
  width: 3.5em;
  text-align: right;
  color: var(--text-secondary);
  font-size: 11px;
}

.summary-grid {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 12px;
}

.summary-stat {
  display: flex;
  flex-direction: column;
  align-items: center;
  padding: 8px;
  background: var(--bg);
  border-radius: var(--radius);
}

.stat-value {
  font-size: 16px;
  font-weight: 600;
  color: var(--text);
  font-family: "Cascadia Code", "JetBrains Mono", "Fira Code", monospace;
}

.stat-label {
  font-size: 11px;
  color: var(--text-secondary);
  margin-top: 2px;
}

.exit-section {
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: var(--radius);
  padding: 16px 20px;
  margin-bottom: 16px;
}

.raw-log-section {
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: var(--radius);
}

.raw-log-summary {
  padding: 12px 16px;
  font-size: 13px;
  font-weight: 500;
  color: var(--text-secondary);
  cursor: pointer;
  user-select: none;
}

.raw-log-summary:hover {
  color: var(--accent);
}

.log-scroll {
  max-height: 320px;
  overflow-y: auto;
  background: var(--bg);
  border-top: 1px solid var(--border);
  padding: 8px 12px;
  font-family: "Cascadia Code", "JetBrains Mono", "Fira Code", monospace;
  font-size: 11px;
  line-height: 1.6;
}

.log-line {
  white-space: pre-wrap;
  word-break: break-all;
  color: var(--text);
}

.log-error {
  color: var(--danger);
}

.visually-hidden {
  position: absolute;
  width: 1px;
  height: 1px;
  padding: 0;
  margin: -1px;
  overflow: hidden;
  clip: rect(0, 0, 0, 0);
  border: 0;
}
</style>
