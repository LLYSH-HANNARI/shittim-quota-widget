@echo off
setlocal
chcp 65001 >nul

set "CDP_PORT=%~1"
if "%CDP_PORT%"=="" set "CDP_PORT=9222"

set "AGY_EXE=%ANTIGRAVITY_EXE%"
if not "%AGY_EXE%"=="" if exist "%AGY_EXE%" goto :launch

for %%P in (
  "%LOCALAPPDATA%\Programs\antigravity\Antigravity.exe"
  "%LOCALAPPDATA%\Programs\Antigravity\Antigravity.exe"
  "%LOCALAPPDATA%\Antigravity\Antigravity.exe"
  "%ProgramFiles%\Antigravity\Antigravity.exe"
  "%ProgramFiles(x86)%\Antigravity\Antigravity.exe"
  "D:\Antigravity IDE\Antigravity IDE.exe"
  "C:\Antigravity IDE\Antigravity IDE.exe"
  "%LOCALAPPDATA%\Programs\Antigravity IDE\Antigravity IDE.exe"
) do (
  if exist %%~P (
    set "AGY_EXE=%%~P"
    goto :launch
  )
)

echo [ShittimQuotaWidget] 未在常见安装目录找到 Antigravity IDE.exe / Antigravity.exe
echo 可直接在挂件控制面板点击「一键创建桌面快捷方式」自动识别安装路径，
echo 或设置环境变量 ANTIGRAVITY_EXE 指向主程序后重试。
pause
exit /b 1

:launch
echo [ShittimQuotaWidget] 正在以本机 CDP 端口 %CDP_PORT% 启动 Antigravity（不修改任何原生文件）...
start "" "%AGY_EXE%" --remote-debugging-port=%CDP_PORT%
exit /b 0
