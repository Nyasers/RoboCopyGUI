use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, Read, Write};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter};

#[tauri::command]
async fn run_robocopy(app: AppHandle, args: Vec<String>) -> Result<(), String> {
    // 日志目录：exe 所在目录下的 logs/
    let exe_dir = std::env::current_exe()
        .map_err(|e| format!("无法获取程序路径: {}", e))?
        .parent()
        .ok_or_else(|| "无法获取程序目录".to_string())?
        .to_path_buf();

    let log_dir = exe_dir.join("logs");
    fs::create_dir_all(&log_dir).map_err(|e| format!("无法创建日志目录: {}", e))?;

    let ts = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let log_path = log_dir.join(format!("robocopy-{}.log", ts));
    let log_path_str = log_path.to_string_lossy().to_string();

    // 通知前端日志路径
    let _ = app.emit("robocopy-logpath", &log_path_str);

    let file = Arc::new(Mutex::new(
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)
            .map_err(|e| format!("无法创建日志文件: {}", e))?,
    ));

    // 写文件头
    {
        let header = format!(
            "RoboCopyGUI 日志\r\n开始时间: {}\r\n命令: robocopy {}\r\n\r\n",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
            args.join(" ")
        );
        let mut f = file.lock().unwrap();
        f.write_all(header.as_bytes()).ok();
    }

    let app_clone = app.clone();
    let file_clone = Arc::clone(&file);

    // 后台线程管理子进程，避免阻塞 Tauri IPC
    std::thread::spawn(move || {
        let mut cmd = Command::new("robocopy");
        cmd.args(&args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                let _ = app_clone.emit("robocopy-stderr", format!("无法启动 robocopy: {}", e));
                let _ = app_clone.emit("robocopy-exit", -1);
                return;
            }
        };

        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();

        let a1 = app_clone.clone();
        let f1 = Arc::clone(&file_clone);
        let h1 = std::thread::spawn(move || {
            pipe_lines(stdout, "robocopy-stdout", &a1, &f1);
        });

        let a2 = app_clone.clone();
        let f2 = Arc::clone(&file_clone);
        let h2 = std::thread::spawn(move || {
            pipe_lines(stderr, "robocopy-stderr", &a2, &f2);
        });

        let status = match child.wait() {
            Ok(s) => s,
            Err(e) => {
                let _ = app_clone.emit("robocopy-stderr", format!("等待 robocopy 结束失败: {}", e));
                let _ = app_clone.emit("robocopy-exit", -1);
                return;
            }
        };

        let code = status.code().unwrap_or(-1);

        // 等待管道读取线程全部结束，确保进度数据已发完
        h1.join().ok();
        h2.join().ok();

        // 写文件尾
        {
            let mut f = file_clone.lock().unwrap();
            let _ = writeln!(f, "\r\n退出码: {} ({})", code, exit_desc(code));
        }

        let _ = app_clone.emit("robocopy-exit", code);
    });

    Ok(())
}

fn exit_desc(code: i32) -> &'static str {
    match code {
        0 => "无文件复制",
        1 => "复制成功",
        2 => "有额外文件",
        3 => "复制成功 + 额外文件",
        4 => "有文件不匹配",
        5 => "复制成功 + 不匹配",
        6 => "额外文件 + 不匹配",
        7 => "全部成功",
        8 => "部分失败",
        _ => "严重错误",
    }
}

fn pipe_lines<R: Read + Send + 'static>(
    reader: R,
    event: &str,
    app: &AppHandle,
    file: &Arc<Mutex<File>>,
) {
    let mut batch = Vec::new();
    let mut buf = Vec::new();
    for byte in BufReader::new(reader).bytes().flatten() {
        if byte == b'\r' || byte == b'\n' {
            if !buf.is_empty() {
                flush_line(&mut buf, &mut batch, file);
            }
        } else {
            buf.push(byte);
        }
        // 每攒够 30 行发一批
        if batch.len() >= 30 {
            emit_batch(&batch, event, app);
            batch.clear();
        }
    }
    if !buf.is_empty() {
        flush_line(&mut buf, &mut batch, file);
    }
    if !batch.is_empty() {
        emit_batch(&batch, event, app);
    }
}

fn flush_line(buf: &mut Vec<u8>, batch: &mut Vec<String>, file: &Arc<Mutex<File>>) {
    let (decoded, _, _) = encoding_rs::GBK.decode(buf);
    let line = decoded.trim_end_matches('\r').trim_end_matches('\n').to_string();
    if !line.is_empty() {
        if let Ok(mut f) = file.lock() {
            let _ = writeln!(f, "{}", line);
        }
        batch.push(line);
    }
    buf.clear();
}

fn emit_batch(batch: &[String], event: &str, app: &AppHandle) {
    let payload = batch.join("\n");
    let _ = app.emit(event, &payload);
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
