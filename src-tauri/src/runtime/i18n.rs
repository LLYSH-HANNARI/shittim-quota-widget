//! Rust 后端三语本地化模块（简体中文 / 日本語 / English）
//!
//! 覆盖系统托盘、桌宠右键菜单、设置窗口标题、本机 CDP 引导反馈与自动更新提示。

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiLang {
    Zh,
    Jp,
    En,
}

impl UiLang {
    pub fn from_code(code: &str) -> Self {
        match code.trim().to_ascii_lowercase().as_str() {
            "zh" | "zh-cn" | "zh-tw" | "zh-hk" => Self::Zh,
            "jp" | "ja" | "ja-jp" => Self::Jp,
            _ => Self::En,
        }
    }

    #[cfg(test)]
    pub fn as_code(self) -> &'static str {
        match self {
            Self::Zh => "zh",
            Self::Jp => "jp",
            Self::En => "en",
        }
    }
}

#[inline]
pub fn pick(lang: UiLang, zh: &'static str, jp: &'static str, en: &'static str) -> &'static str {
    match lang {
        UiLang::Zh => zh,
        UiLang::Jp => jp,
        UiLang::En => en,
    }
}

pub fn lang_native_name(code: &str) -> &'static str {
    match UiLang::from_code(code) {
        UiLang::Zh => "中文",
        UiLang::Jp => "日本語",
        UiLang::En => "English",
    }
}

pub fn app_title_with_version(lang: UiLang, version: &str) -> String {
    match lang {
        UiLang::Zh => format!("什亭额度挂件 v{version}"),
        UiLang::Jp => format!("シッテム クォータウィジェット v{version}"),
        UiLang::En => format!("Shittim Quota Widget v{version}"),
    }
}

pub fn settings_window_title(lang: UiLang) -> &'static str {
    pick(
        lang,
        "什亭额度挂件 // 控制面板",
        "シッテム クォータウィジェット // 設定パネル",
        "Shittim Quota Widget // Settings",
    )
}

pub fn menu_follow_system(lang: UiLang, sys_code: &str) -> String {
    let label = lang_native_name(sys_code);
    match lang {
        UiLang::Zh => format!("跟随系统 · {label}"),
        UiLang::Jp => format!("システムに従う · {label}"),
        UiLang::En => format!("Follow System · {label}"),
    }
}

pub fn menu_click_through(lang: UiLang, shortcut: &str) -> String {
    match lang {
        UiLang::Zh => format!("鼠标穿透 · {shortcut} 恢复"),
        UiLang::Jp => format!("クリックスルー · {shortcut} で解除"),
        UiLang::En => format!("Click-Through · {shortcut} to restore"),
    }
}

pub fn cdp_shortcut_filename(lang: UiLang) -> &'static str {
    pick(
        lang,
        "Antigravity (额度同步版).lnk",
        "Antigravity (クォータ同期).lnk",
        "Antigravity (Quota Sync).lnk",
    )
}

pub fn cdp_shortcut_created(lang: UiLang, port: u16) -> String {
    match lang {
        UiLang::Zh => format!(
            "已在桌面生成「Antigravity (额度同步版)」快捷方式（端口 {port}），彻底退出当前 Antigravity 后双击该图标即可自动同步剩余额度"
        ),
        UiLang::Jp => format!(
            "デスクトップに「Antigravity (クォータ同期)」ショートカットを作成しました（ポート {port}）。Antigravity を完全に終了してからこのアイコンで起動すると残量が自動同期されます"
        ),
        UiLang::En => format!(
            "Created desktop shortcut \"Antigravity (Quota Sync)\" (port {port}). Fully quit Antigravity and launch it from this shortcut to sync remaining quotas."
        ),
    }
}

pub fn cdp_shortcuts_patched(lang: UiLang, count: usize, port: u16) -> String {
    match lang {
        UiLang::Zh => format!(
            "已修补 {count} 个现有 Antigravity 快捷方式（端口 {port}，原参数已备份可随时还原）。彻底退出当前 Antigravity 后直接双击原图标即可生效！"
        ),
        UiLang::Jp => format!(
            "既存の Antigravity ショートカットを {count} 件更新しました（ポート {port}、元の引数はバックアップ済みで復元可能）。Antigravity を完全終了してから元のアイコンで起動してください。"
        ),
        UiLang::En => format!(
            "Patched {count} Antigravity shortcut(s) (port {port}; original arguments backed up and restorable). Fully quit Antigravity and relaunch from your usual icon."
        ),
    }
}

pub fn cdp_shortcuts_restored(lang: UiLang, count: usize) -> String {
    match lang {
        UiLang::Zh => format!("已将 {count} 个 Antigravity 快捷方式还原为原始启动参数"),
        UiLang::Jp => format!("{count} 件の Antigravity ショートカットを元の起動引数へ復元しました"),
        UiLang::En => format!("Restored {count} Antigravity shortcut(s) to original launch arguments."),
    }
}

pub fn cdp_already_connected(lang: UiLang, port: u16) -> String {
    match lang {
        UiLang::Zh => format!("当前已连接本机同步端口 {port}，直接点「立即刷新」即可同步额度"),
        UiLang::Jp => format!("ローカル同期ポート {port} に接続済みです。「今すぐ更新」で最新残量を取得できます"),
        UiLang::En => format!("Already connected to local sync port {port}. Click Refresh to update quotas."),
    }
}

pub fn cdp_exe_not_found(lang: UiLang) -> &'static str {
    pick(
        lang,
        "未自动检测到 Antigravity.exe 安装路径，请先打开一次 Antigravity 桌面端后重试。",
        "Antigravity.exe のインストール先を自動検出できませんでした。Antigravity を一度起動してから再試行してください。",
        "Could not detect Antigravity.exe automatically. Please launch Antigravity once and try again.",
    )
}

pub fn cdp_need_quit_first(lang: UiLang, exe_name: &str, port: u16) -> String {
    match lang {
        UiLang::Zh => format!(
            "检测到 {exe_name} 仍在后台运行（含系统托盘驻留）但未开启端口 {port}。请先从任务栏托盘右键彻底退出 {exe_name}，再点击本按钮启动。"
        ),
        UiLang::Jp => format!(
            "{exe_name} がポート {port} 無効のままバックグラウンドで実行中です。タスクトレイから {exe_name} を完全に終了してから再度クリックしてください。"
        ),
        UiLang::En => format!(
            "{exe_name} is still running in the background without port {port} enabled. Please fully quit {exe_name} from the system tray and try again."
        ),
    }
}

pub fn cdp_launched(lang: UiLang, exe_name: &str, port: u16) -> String {
    match lang {
        UiLang::Zh => format!(
            "已以额度同步模式拉起 {exe_name}（端口 {port}），待主窗口加载完成约 3–7 秒后将自动同步 5H/1W 进度条！"
        ),
        UiLang::Jp => format!(
            "同期モードで {exe_name} を起動しました（ポート {port}）。ウィンドウ読み込み後 3〜7 秒ほどで 5H/1W ゲージが自動同期されます。"
        ),
        UiLang::En => format!(
            "Launched {exe_name} in quota sync mode (port {port}). Quota bars will sync automatically in 3–7 seconds once loaded."
        ),
    }
}

pub fn cdp_err_backup_path(lang: UiLang) -> &'static str {
    pick(
        lang,
        "无法定位快捷方式备份路径",
        "ショートカットのバックアップ先を取得できません",
        "Unable to locate shortcut backup directory",
    )
}

pub fn cdp_err_patch_failed(lang: UiLang) -> &'static str {
    pick(
        lang,
        "扫描并修补现有快捷方式失败",
        "既存ショートカットのスキャンまたは更新に失敗しました",
        "Failed to scan and patch existing shortcuts",
    )
}

pub fn cdp_err_no_shortcuts_use_create(lang: UiLang) -> &'static str {
    pick(
        lang,
        "未在桌面或开始菜单找到指向 Antigravity.exe 的现有快捷方式，请使用「创建桌面快捷方式」",
        "デスクトップやスタートメニューに Antigravity.exe のショートカットが見つかりませんでした。「デスクトップショートカット作成」をご利用ください",
        "No Antigravity.exe shortcut found on Desktop or Start Menu. Please use \"Create Desktop Shortcut\".",
    )
}

pub fn cdp_err_no_shortcuts(lang: UiLang) -> &'static str {
    pick(
        lang,
        "未在桌面或开始菜单找到指向 Antigravity.exe 的现有快捷方式",
        "デスクトップやスタートメニューに Antigravity.exe のショートカットが見つかりませんでした",
        "No Antigravity.exe shortcut found on Desktop or Start Menu",
    )
}

#[cfg(not(windows))]
pub fn cdp_err_windows_only_patch(lang: UiLang) -> &'static str {
    pick(
        lang,
        "当前系统暂不支持修补 Windows 快捷方式",
        "この OS では Windows ショートカットの更新に対応していません",
        "Patching Windows shortcuts is only supported on Windows",
    )
}

pub fn cdp_err_desktop_dir(lang: UiLang) -> &'static str {
    pick(
        lang,
        "无法定位桌面目录",
        "デスクトップフォルダを取得できません",
        "Unable to locate Desktop directory",
    )
}

pub fn cdp_err_create_failed(lang: UiLang) -> &'static str {
    pick(
        lang,
        "生成桌面快捷方式失败，请检查桌面写入权限",
        "デスクトップショートカットの作成に失敗しました。書き込み権限を確認してください",
        "Failed to create desktop shortcut. Please check write permissions.",
    )
}

#[cfg(not(windows))]
pub fn cdp_err_windows_only_create(lang: UiLang) -> &'static str {
    pick(
        lang,
        "当前系统暂不支持生成 Windows 桌面快捷方式",
        "この OS では Windows ショートカットの作成に対応していません",
        "Creating Windows shortcuts is only supported on Windows",
    )
}

pub fn updater_err_cache_dir(lang: UiLang) -> &'static str {
    pick(
        lang,
        "无法解析本地更新缓存目录",
        "ローカル更新キャッシュディレクトリを解決できません",
        "Unable to resolve local update cache directory",
    )
}

pub fn updater_err_sha256_portable(lang: UiLang) -> &'static str {
    pick(
        lang,
        "便携更新包 SHA256 校验失败",
        "ポータブル更新パッケージの SHA256 検証に失敗しました",
        "Portable update package SHA256 verification failed",
    )
}

pub fn updater_err_sha256_installer(lang: UiLang) -> &'static str {
    pick(
        lang,
        "安装包 SHA256 校验失败",
        "インストーラーの SHA256 検証に失敗しました",
        "Installer SHA256 verification failed",
    )
}

pub fn updater_err_missing_portable(lang: UiLang, platform: &str) -> String {
    match lang {
        UiLang::Zh => format!("Release 清单缺少当前平台便携包 ({platform})"),
        UiLang::Jp => format!("リリース情報にこの環境向けポータブル版がありません ({platform})"),
        UiLang::En => format!("Release manifest is missing portable asset for {platform}"),
    }
}

pub fn updater_err_missing_installer(lang: UiLang, platform: &str) -> String {
    match lang {
        UiLang::Zh => format!("Release 清单缺少当前平台安装包 ({platform})"),
        UiLang::Jp => format!("リリース情報にこの環境向けインストーラーがありません ({platform})"),
        UiLang::En => format!("Release manifest is missing installer asset for {platform}"),
    }
}

pub fn quota_refresh_cdp_disabled(lang: UiLang) -> &'static str {
    pick(
        lang,
        "已同步三端本地日志（额度同步已在面板关闭）",
        "ローカルログを更新しました（残量同期は設定でオフ）",
        "Local usage logs synced (live quota sync is disabled)",
    )
}

pub fn quota_refresh_cdp_synced(lang: UiLang, h5: &str, w1: &str) -> String {
    match lang {
        UiLang::Zh => format!("已同步剩余额度（5H: {h5}, 1W: {w1}）"),
        UiLang::Jp => format!("残量を同期しました（5H: {h5}, 1W: {w1}）"),
        UiLang::En => format!("Quotas synced (5H: {h5}, 1W: {w1})"),
    }
}

pub fn quota_refresh_cdp_connected_no_cache(lang: UiLang) -> &'static str {
    pick(
        lang,
        "已连接同步端口，请在 Antigravity 中打开一次 Settings → Models 刷新缓存",
        "同期ポートに接続済みです。Antigravity で Settings → Models を一度開いてキャッシュを更新してください",
        "Connected to sync port. Open Settings → Models once in Antigravity to refresh quota cache.",
    )
}

pub fn quota_refresh_cdp_offline(lang: UiLang, port: u16) -> String {
    match lang {
        UiLang::Zh => format!("已同步三端日志（未检测到端口 {port}，可在控制面板一键配置同步快捷方式）"),
        UiLang::Jp => format!("ローカルログを更新しました（ポート {port} 未検出。設定パネルから同期用ショートカットを作成できます）"),
        UiLang::En => format!("Local logs synced (port {port} offline; configure sync shortcut in Settings)"),
    }
}

pub fn expressions_readme_multilingual() -> &'static str {
    "\
Shittim Quota Widget — Custom Expression Pack Guide
什亭额度挂件 — 自定义表情差分包使用说明
シッテム クォータウィジェット — カスタム表情パックガイド
================================================================

[中文]
内置已自带阿罗娜（35 张）与普拉娜（22 张）完整立绘差分，切换 2D 模式即可使用。
将透明背景图片（PNG / WebP / APNG / GIF）放入对应角色目录即可自动热覆盖：
- arona/ 放阿罗娜图片
- plana/ 放普拉娜图片
支持按状态命名（idle.png / thinking.png / warning.png / error.png / success.png / petting.png / pressed.png / multi_harness.png / theme_conflict.png）或按编号命名（arona_spr_04.png / 04.png）。

[English]
Built-in 2D sprites for Arona (35) and Plana (22) are included. Switch to 2D mode to use them.
Drop transparent images (PNG / WebP / APNG / GIF) into the character folders below to override built-in sprites (hot-reloaded):
- arona/ for Arona sprites
- plana/ for Plana sprites
Name files by state (idle.png, thinking.png, warning.png, error.png, success.png, petting.png, pressed.png, multi_harness.png, theme_conflict.png) or sprite code (arona_spr_04.png, 04.png).

[日本語]
アロナ（35 枚）とプラナ（22 枚）の 2D 差分を内蔵しています。2D モードへ切り替えると利用できます。
透過画像（PNG / WebP / APNG / GIF）を下記のフォルダへ入れると自動で差し替えられます：
- arona/ アロナ用画像
- plana/ プラナ用画像
状態名（idle.png / thinking.png / warning.png / error.png / success.png / petting.png / pressed.png / multi_harness.png / theme_conflict.png）または差分番号（arona_spr_04.png / 04.png）で命名してください。
"
}
