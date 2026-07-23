use std::io::{BufReader, Read};
use std::process::{Command, Stdio};
use tauri::{AppHandle, Emitter};

#[tauri::command]
fn run_robocopy(app: AppHandle, args: Vec<String>) -> Result<i32, String> {
    let mut child = Command::new("robocopy")
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(Stdio::null())
        .spawn()
        .map_err(|e| format!("无法启动 robocopy: {}", e))?;

    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();

    let app_out = app.clone();
    std::thread::spawn(move || {
        pipe_lines(stdout, "robocopy-stdout", &app_out);
    });

    let app_err = app.clone();
    std::thread::spawn(move || {
        pipe_lines(stderr, "robocopy-stderr", &app_err);
    });

    let status = child
        .wait()
        .map_err(|e| format!("等待 robocopy 结束失败: {}", e))?;

    Ok(status.code().unwrap_or(-1))
}

/// 逐字节读取管道，按行用 GBK 解码并发射为 Tauri 事件
fn pipe_lines<R: Read + Send + 'static>(reader: R, event: &str, app: &AppHandle) {
    let mut buf = Vec::new();
    for byte in BufReader::new(reader).bytes().flatten() {
        buf.push(byte);
        if byte == b'\n' {
            emit_line(&buf, event, app);
            buf.clear();
        }
    }
    if !buf.is_empty() {
        emit_line(&buf, event, app);
    }
}

fn emit_line(raw: &[u8], event: &str, app: &AppHandle) {
    // GBK 解码，fallback 到 replacement 字符
    let (decoded, _, _) = encoding_rs::GBK.decode(raw);
    let line = decoded.trim_end_matches('\r').trim_end_matches('\n');
    if !line.is_empty() {
        let _ = app.emit(event, line);
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![run_robocopy])
        .run(tauri::generate_context!())
        .expect("启动 RoboCopyGUI 失败");
}
