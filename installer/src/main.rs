mod paths;
mod plugin;
mod updater;
mod watcher;

use anyhow::Result;
use clap::{Parser, Subcommand};
use paths::{spawn_detached_executable, standalone_app_root};
use plugin::{read_state, write_state, DEFAULT_VERSION, SHELL_VERSION};
use serde::Serialize;
use std::io::{self, Write};
use std::path::PathBuf;
use updater::check_and_apply_standalone_update;
use watcher::{
    configure_autostart, is_widget_app_running, probe_harnesses, resolve_widget_app_exe,
    run_monitor_stream, run_watch_harnesses,
};

#[derive(Parser)]
#[command(
    name = "ag-shittim-quota-widget",
    version = DEFAULT_VERSION,
    about = "什亭额度挂件 v2.0 独立守望进程、Win32 前台监控、开机自启与双层热更新引擎"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// 检查并拉取 GitHub Release 轻量热更新包（%LOCALAPPDATA%/ShittimQuotaWidget）
    Update {
        /// 兼容旧调用参数，独立引擎固定走 standalone 模式
        #[arg(long)]
        standalone: bool,
        #[arg(long)]
        background: bool,
        #[arg(long)]
        force: bool,
        #[arg(long)]
        json: bool,
    },
    /// 修改自动更新与镜像配置
    Config {
        #[arg(long)]
        standalone: bool,
        #[arg(long)]
        auto_update: Option<bool>,
        #[arg(long)]
        check_interval_hours: Option<u64>,
        #[arg(long)]
        mirror: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// 单次探测当前运行的 Harness（Antigravity / Codex / DeepSeek）与前台焦点窗口
    ProbeHarnesses {
        #[arg(long)]
        json: bool,
    },
    /// 持续流式输出三端运行态与前台焦点（供独立 Electron 主进程订阅）
    MonitorHarnesses {
        #[arg(long, default_value_t = 600)]
        interval_ms: u64,
    },
    /// 极轻后台守望守护进程（检测到勾选 Harness 启动后拉起独立挂件且防重复）
    WatchHarnesses {
        #[arg(long)]
        app_exe: Option<PathBuf>,
        #[arg(long)]
        dev_repo: Option<PathBuf>,
        #[arg(long, default_value_t = 2)]
        interval_secs: u64,
    },
    /// 配置 Windows 开机随三端自启动（写/删 HKCU Run 并启停守望进程）
    Autostart {
        #[arg(long)]
        enable: Option<bool>,
        #[arg(long)]
        app_exe: Option<PathBuf>,
        #[arg(long)]
        dev_repo: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// 查看独立应用运行态、自启动与三端探测状态
    Status {
        #[arg(long)]
        json: bool,
    },
    /// 输出引擎与外壳版本
    Version,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StatusOutput {
    ok: bool,
    app_root: String,
    app_exe: Option<String>,
    widget_running: bool,
    autostart_enabled: bool,
    state: plugin::PluginState,
    harnesses: watcher::HarnessProbeSnapshot,
}

#[cfg(windows)]
fn init_utf8_console() {
    extern "system" {
        fn SetConsoleOutputCP(code_page_id: u32) -> i32;
        fn SetConsoleCP(code_page_id: u32) -> i32;
    }
    unsafe {
        SetConsoleOutputCP(65001);
        SetConsoleCP(65001);
    }
}

#[cfg(not(windows))]
fn init_utf8_console() {}

fn read_line_trimmed() -> Result<String> {
    let mut buf = String::new();
    let bytes = io::stdin().read_line(&mut buf)?;
    if bytes == 0 {
        return Ok("__EOF__".to_string());
    }
    Ok(buf.trim().to_string())
}

fn pause_for_menu(prompt: &str) {
    println!();
    print!("{prompt}");
    let _ = io::stdout().flush();
    let _ = read_line_trimmed();
}

fn run_interactive_tool() -> Result<()> {
    let app_root = standalone_app_root()?;
    loop {
        let state = read_state(&app_root);
        let app_exe = resolve_widget_app_exe(None);
        let running = is_widget_app_running();
        let autostart = configure_autostart(None, app_exe.as_deref(), None).ok();
        let harnesses = probe_harnesses();

        println!();
        println!("================================================================");
        println!("   SHITTIM QUOTA WIDGET v{DEFAULT_VERSION} // 独立挂件辅助管理工具");
        println!("   架构: 纯独立 Electron 桌面应用（绝不修改 Antigravity 文件）");
        println!("================================================================");
        println!(
            "[当前状态] 独立挂件运行中: {} | 随三端自启: {}",
            if running { "是" } else { "否" },
            if autostart.as_ref().map(|a| a.enabled).unwrap_or(false) {
                "已开启"
            } else {
                "未开启"
            }
        );
        println!(
            "  独立程序: {}",
            app_exe
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "未检测到（请先运行 Shittim Quota Widget 安装包或 npm run start:dev）".to_string())
        );
        println!("  运行中 Harness: {:?}", harnesses.running);
        println!("  热更新目录: {}", app_root.display());
        println!();
        println!("请选择操作:");
        println!("  [1] 启动独立什亭额度挂件");
        println!("  [2] 切换「随三端自动启动」开关");
        println!("  [3] 检查 GitHub Release 独立热更新");
        println!("  [0] 退出");
        println!();
        print!("请输入数字编号 (0-3) 后按 Enter: ");
        io::stdout().flush()?;

        let input = read_line_trimmed()?;
        if input == "__EOF__" {
            break;
        }
        if input.is_empty() {
            continue;
        }
        println!();
        match input.as_str() {
            "1" => {
                if let Some(exe) = app_exe {
                    match spawn_detached_executable(&exe) {
                        Ok(()) => println!("[完成] 已拉起独立挂件：{}", exe.display()),
                        Err(err) => eprintln!("[错误] 启动失败: {err:#}"),
                    }
                } else {
                    println!("[提示] 未找到 Shittim Quota Widget.exe，请先安装独立版或在项目目录运行 npm run start:dev。");
                }
                pause_for_menu("按 Enter 返回主菜单...");
            }
            "2" => {
                let next_enable = !autostart.as_ref().map(|a| a.enabled).unwrap_or(false);
                match configure_autostart(Some(next_enable), app_exe.as_deref(), None) {
                    Ok(st) => println!(
                        "[完成] 随三端自启动已{}",
                        if st.enabled { "开启" } else { "关闭" }
                    ),
                    Err(err) => eprintln!("[错误] 设置自启动失败: {err:#}"),
                }
                pause_for_menu("按 Enter 返回主菜单...");
            }
            "3" => match check_and_apply_standalone_update(false, true) {
                Ok(res) => match res.status.as_str() {
                    "updated" | "updated_shell" => {
                        println!(
                            "[完成] 已下载并校验新版本 v{}，重启独立挂件即可生效！",
                            res.version.unwrap_or_default()
                        );
                    }
                    _ => {
                        println!(
                            "[提示] 当前已是最新版本 (v{})。",
                            res.version.unwrap_or(state.version)
                        );
                    }
                },
                Err(err) => eprintln!("[错误] 检查更新失败: {err:#}"),
            },
            "0" | "q" | "Q" => {
                println!("已退出。");
                break;
            }
            _ => println!("[提示] 请输入 0 到 3 之间的数字。"),
        }
    }
    Ok(())
}

fn main() {
    init_utf8_console();
    let cli = Cli::parse();

    let exit_code = match cli.command {
        None => match run_interactive_tool() {
            Ok(_) => 0,
            Err(err) => {
                eprintln!("\n[错误] {err:#}");
                pause_for_menu("按 Enter 键退出...");
                1
            }
        },
        Some(Commands::Update {
            standalone: _,
            background,
            force,
            json,
        }) => match check_and_apply_standalone_update(background, force) {
            Ok(res) => {
                if json {
                    println!("{}", serde_json::to_string(&res).unwrap_or_default());
                } else {
                    println!("[更新状态] {} ({:?})", res.status, res.version);
                }
                0
            }
            Err(err) => {
                if json {
                    println!(
                        "{}",
                        serde_json::json!({ "ok": false, "status": "error", "error": format!("{err:#}") })
                    );
                } else {
                    eprintln!("[更新失败] {err:#}");
                }
                1
            }
        },
        Some(Commands::Config {
            standalone: _,
            auto_update,
            check_interval_hours,
            mirror,
            json,
        }) => (|| -> Result<i32> {
            let root = standalone_app_root()?;
            let mut state = read_state(&root);
            if let Some(v) = auto_update {
                state.auto_update = v;
            }
            if let Some(h) = check_interval_hours {
                state.check_interval_hours = h.max(1);
            }
            if let Some(m) = mirror {
                state.mirror_prefix = m.trim().to_string();
            }
            write_state(&root, &state)?;
            if json {
                println!("{}", serde_json::json!({ "ok": true, "state": state }));
            } else {
                println!("[完成] 已更新配置");
            }
            Ok(0)
        })()
        .unwrap_or_else(|err| {
            if json {
                println!(
                    "{}",
                    serde_json::json!({ "ok": false, "error": format!("{err:#}") })
                );
            } else {
                eprintln!("[错误] {err:#}");
            }
            1
        }),
        Some(Commands::ProbeHarnesses { json }) => {
            let snap = probe_harnesses();
            if json {
                println!(
                    "{}",
                    serde_json::to_string(&snap).unwrap_or_else(|_| "{}".to_string())
                );
            } else {
                println!(
                    "运行中 Harness: {:?} | 前台焦点: {:?}",
                    snap.running, snap.foreground_harness
                );
            }
            0
        }
        Some(Commands::MonitorHarnesses { interval_ms }) => {
            let _ = run_monitor_stream(interval_ms);
            0
        }
        Some(Commands::WatchHarnesses {
            app_exe,
            dev_repo,
            interval_secs,
        }) => {
            if let Err(err) =
                run_watch_harnesses(app_exe.as_deref(), dev_repo.as_deref(), interval_secs)
            {
                eprintln!("[watcher error] {err:#}");
                1
            } else {
                0
            }
        }
        Some(Commands::Autostart {
            enable,
            app_exe,
            dev_repo,
            json,
        }) => match configure_autostart(enable, app_exe.as_deref(), dev_repo.as_deref()) {
            Ok(st) => {
                if json {
                    println!("{}", serde_json::to_string(&st).unwrap_or_default());
                } else {
                    println!("[自启动] enabled={}", st.enabled);
                }
                0
            }
            Err(err) => {
                if json {
                    println!(
                        "{}",
                        serde_json::json!({ "ok": false, "error": format!("{err:#}") })
                    );
                } else {
                    eprintln!("[错误] {err:#}");
                }
                1
            }
        },
        Some(Commands::Status { json }) => (|| -> Result<i32> {
            let root = standalone_app_root()?;
            let state = read_state(&root);
            let app_exe = resolve_widget_app_exe(None);
            let autostart_enabled = configure_autostart(None, app_exe.as_deref(), None)
                .map(|a| a.enabled)
                .unwrap_or(false);
            let out = StatusOutput {
                ok: true,
                app_root: root.to_string_lossy().to_string(),
                app_exe: app_exe.map(|p| p.to_string_lossy().to_string()),
                widget_running: is_widget_app_running(),
                autostart_enabled,
                state,
                harnesses: probe_harnesses(),
            };
            if json {
                println!("{}", serde_json::to_string(&out)?);
            } else {
                println!(
                    "独立挂件运行中: {} | 自启动: {} | 当前版本: v{}",
                    out.widget_running, out.autostart_enabled, out.state.version
                );
            }
            Ok(0)
        })()
        .unwrap_or_else(|err| {
            if json {
                println!(
                    "{}",
                    serde_json::json!({ "ok": false, "error": format!("{err:#}") })
                );
            } else {
                eprintln!("[错误] {err:#}");
            }
            1
        }),
        Some(Commands::Version) => {
            println!("{DEFAULT_VERSION} (shell={SHELL_VERSION})");
            0
        }
    };

    std::process::exit(exit_code);
}
