@echo off
chcp 65001 >nul
cd /d "%~dp0\.."
echo ================================================================
echo   什亭额度挂件 v2.0 — 独立 Electron 桌面应用启动脚本
echo   （纯独立进程，绝不修改 Antigravity / Codex / DSH 原生文件）
echo ================================================================
if not exist "node_modules\electron" (
  echo [1/3] 首次运行，正在安装 Node 依赖...
  call npm install
  if errorlevel 1 exit /b 1
)
if not exist "installer\target\release\ag-shittim-quota-widget.exe" (
  echo [2/3] 未发现 Rust 守望与监控引擎，正在编译...
  cargo build --release --manifest-path installer\Cargo.toml
  if errorlevel 1 exit /b 1
)
echo [3/3] 正在启动独立 Electron 什亭额度挂件（开发热加载模式）...
call npm run start:dev
