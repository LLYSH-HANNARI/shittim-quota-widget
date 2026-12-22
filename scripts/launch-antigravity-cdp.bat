@echo off
setlocal
chcp 65001 >nul

set "CDP_PORT=%~1"
if "%CDP_PORT%"=="" set "CDP_PORT=9222"

set "AGY_EXE=%ANTIGRAVITY_EXE%"
if not "%AGY_EXE%"=="" if exist "%AGY_EXE%" goto :launch

for %%P in (
  "%LOCALAPPDATA%\Programs\Antigravity\Antigravity.exe"
  "%LOCALAPPDATA%\Antigravity\Antigravity.exe"
  "%ProgramFiles%\Antigravity\Antigravity.exe"
  "%ProgramFiles(x86)%\Antigravity\Antigravity.exe"
) do (
  if exist %%~P (
    set "AGY_EXE=%%~P"
    goto :launch
  )
)

echo [ShittimQuotaWidget] 未在常见安装目录找到 Antigravity.exe
echo 可手动设置环境变量 ANTIGRAVITY_EXE 指向 Antigravity.exe 后重试，
echo 或在 Antigravity 桌面快捷方式目标末尾追加: --remote-debugging-port=%CDP_PORT%
pause
exit /b 1

:launch
echo [ShittimQuotaWidget] 正在以本机 CDP 端口 %CDP_PORT% 启动 Antigravity（不修改任何原生文件）...
start "" "%AGY_EXE%" --remote-debugging-port=%CDP_PORT%
exit /b 0
