//! 各厂商官网 API 真实模型定价引擎（统一按 USD / 1M tokens 结算）
//!
//! 数据来源（2026–2027 官网公开按量计费标准）：
//! - Google Gemini API: https://ai.google.dev/gemini-api/docs/pricing
//! - OpenAI API: https://openai.com/api/pricing / https://developers.openai.com
//! - DeepSeek API: https://api-docs.deepseek.com/quick_start/pricing
//! - Anthropic Claude API（Antigravity 内可调用）: https://www.anthropic.com/pricing
//!
//! 关键计费细则与已知边界：
//! - 跨端统一按归一化后的 `model` ID 匹配单价（例如在 Codex 中挂载 `deepseek-flash`
//!   或在 Antigravity 中调用 `claude-opus-5-5-medium` 均按真实模型计价）；
//! - 未识别模型 / 占位符（如 `MODEL_PLACEHOLDER_*`）或旧记录缺失 `model` 时，
//!   按所属端主力模型兜底（Antigravity -> Gemini 4 Neon，Codex -> GPT-5.3-Codex/5.2 档，
//!   DeepSeek -> deepseek-flash）；
//! - DeepSeek 模型按记录发生时间戳（UTC）自动适用峰谷 5 折分时：
//!   周一至周五 UTC 01:00–04:00 & 06:00–10:00（北京时间 09:00–12:00 & 14:00–18:00）全价，
//!   其余时段与周末半价（已知边界：未内置每年变动的中国国务院法定节假日及调休补班表）；
//! - 超长上下文阶梯（Gemini 3.1 Pro > 200K、Gemini 2.5 Pro > 200K、GPT-5.4 / 5.4-Pro > 272K、
//!   Claude Haiku 5.5 > 100K）按单步总输入 tokens（未命中 + 缓存读取 + 缓存写入）自动切换档位。

use chrono::{Datelike, TimeZone, Timelike, Utc, Weekday};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LongContextTier {
    pub threshold_tokens: u64,
    pub input_per_million: f64,
    pub cache_read_per_million: f64,
    pub cache_write_per_million: f64,
    pub output_per_million: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelPricing {
    pub canonical_id: &'static str,
    pub input_per_million: f64,
    pub cache_read_per_million: f64,
    pub cache_write_per_million: f64,
    pub output_per_million: f64,
    pub long_context: Option<LongContextTier>,
    pub off_peak_half_price: bool,
}

// ==================== Google Gemini API ====================

const GEMINI_4_CARBON: ModelPricing = ModelPricing {
    canonical_id: "gemini-4-carbon",
    input_per_million: 4.00,
    cache_read_per_million: 0.20,
    cache_write_per_million: 4.00,
    output_per_million: 20.00,
    long_context: None,
    off_peak_half_price: false,
};

/// Gemini 4 Argon（2026-12-01 起标准价 $4/$20，12-15 起官方路由至 Carbon）
const GEMINI_4_ARGON: ModelPricing = ModelPricing {
    canonical_id: "gemini-4-argon",
    input_per_million: 4.00,
    cache_read_per_million: 0.20,
    cache_write_per_million: 4.00,
    output_per_million: 20.00,
    long_context: None,
    off_peak_half_price: false,
};

const GEMINI_4_NEON: ModelPricing = ModelPricing {
    canonical_id: "gemini-4-neon",
    input_per_million: 3.00,
    cache_read_per_million: 0.15,
    cache_write_per_million: 3.00,
    output_per_million: 15.00,
    long_context: None,
    off_peak_half_price: false,
};

const GEMINI_4_HELIUM: ModelPricing = ModelPricing {
    canonical_id: "gemini-4-helium",
    input_per_million: 1.50,
    cache_read_per_million: 0.075,
    cache_write_per_million: 1.50,
    output_per_million: 7.50,
    long_context: None,
    off_peak_half_price: false,
};

const GEMINI_4_HYDROGEN: ModelPricing = ModelPricing {
    canonical_id: "gemini-4-hydrogen",
    input_per_million: 1.50,
    cache_read_per_million: 0.075,
    cache_write_per_million: 1.50,
    output_per_million: 7.50,
    long_context: None,
    off_peak_half_price: false,
};

const GEMINI_3_8_FLASH: ModelPricing = ModelPricing {
    canonical_id: "gemini-3.8-flash",
    input_per_million: 1.50,
    cache_read_per_million: 0.075,
    cache_write_per_million: 1.50,
    output_per_million: 7.50,
    long_context: None,
    off_peak_half_price: false,
};

const GEMINI_3_1_PRO: ModelPricing = ModelPricing {
    canonical_id: "gemini-3.1-pro",
    input_per_million: 2.00,
    cache_read_per_million: 0.20,
    cache_write_per_million: 2.00,
    output_per_million: 12.00,
    long_context: Some(LongContextTier {
        threshold_tokens: 200_000,
        input_per_million: 4.00,
        cache_read_per_million: 0.40,
        cache_write_per_million: 4.00,
        output_per_million: 18.00,
    }),
    off_peak_half_price: false,
};

const GEMINI_3_FLASH: ModelPricing = ModelPricing {
    canonical_id: "gemini-3-flash",
    input_per_million: 0.50,
    cache_read_per_million: 0.05,
    cache_write_per_million: 0.50,
    output_per_million: 3.00,
    long_context: None,
    off_peak_half_price: false,
};

const GEMINI_3_1_FLASH_LITE: ModelPricing = ModelPricing {
    canonical_id: "gemini-3.1-flash-lite",
    input_per_million: 0.25,
    cache_read_per_million: 0.025,
    cache_write_per_million: 0.25,
    output_per_million: 1.50,
    long_context: None,
    off_peak_half_price: false,
};

const GEMINI_2_5_PRO: ModelPricing = ModelPricing {
    canonical_id: "gemini-2.5-pro",
    input_per_million: 1.25,
    cache_read_per_million: 0.125,
    cache_write_per_million: 1.25,
    output_per_million: 10.00,
    long_context: Some(LongContextTier {
        threshold_tokens: 200_000,
        input_per_million: 2.50,
        cache_read_per_million: 0.25,
        cache_write_per_million: 2.50,
        output_per_million: 15.00,
    }),
    off_peak_half_price: false,
};

const GEMINI_2_5_FLASH_LITE: ModelPricing = ModelPricing {
    canonical_id: "gemini-2.5-flash-lite",
    input_per_million: 0.10,
    cache_read_per_million: 0.01,
    cache_write_per_million: 0.10,
    output_per_million: 0.40,
    long_context: None,
    off_peak_half_price: false,
};

const GEMINI_2_5_FLASH: ModelPricing = ModelPricing {
    canonical_id: "gemini-2.5-flash",
    input_per_million: 0.30,
    cache_read_per_million: 0.03,
    cache_write_per_million: 0.30,
    output_per_million: 2.50,
    long_context: None,
    off_peak_half_price: false,
};

const GEMINI_2_0_FLASH: ModelPricing = ModelPricing {
    canonical_id: "gemini-2.0-flash",
    input_per_million: 0.10,
    cache_read_per_million: 0.025,
    cache_write_per_million: 0.10,
    output_per_million: 0.40,
    long_context: None,
    off_peak_half_price: false,
};

// ==================== Anthropic Claude API ====================

const CLAUDE_OPUS_5_5: ModelPricing = ModelPricing {
    canonical_id: "claude-opus-5.5",
    input_per_million: 4.00,
    cache_read_per_million: 0.20,
    cache_write_per_million: 5.00,
    output_per_million: 20.00,
    long_context: None,
    off_peak_half_price: false,
};

const CLAUDE_SONNET_5_5: ModelPricing = ModelPricing {
    canonical_id: "claude-sonnet-5.5",
    input_per_million: 2.00,
    cache_read_per_million: 0.10,
    cache_write_per_million: 2.50,
    output_per_million: 10.00,
    long_context: None,
    off_peak_half_price: false,
};

const CLAUDE_HAIKU_5_5: ModelPricing = ModelPricing {
    canonical_id: "claude-haiku-5.5",
    input_per_million: 0.10,
    cache_read_per_million: 0.01,
    cache_write_per_million: 0.125,
    output_per_million: 0.50,
    long_context: Some(LongContextTier {
        threshold_tokens: 100_000,
        input_per_million: 0.50,
        cache_read_per_million: 0.05,
        cache_write_per_million: 0.625,
        output_per_million: 2.50,
    }),
    off_peak_half_price: false,
};

const CLAUDE_OPUS_4_5: ModelPricing = ModelPricing {
    canonical_id: "claude-opus-4.5",
    input_per_million: 5.00,
    cache_read_per_million: 0.50,
    cache_write_per_million: 6.25,
    output_per_million: 25.00,
    long_context: None,
    off_peak_half_price: false,
};

const CLAUDE_OPUS_4_LEGACY: ModelPricing = ModelPricing {
    canonical_id: "claude-opus-4",
    input_per_million: 15.00,
    cache_read_per_million: 1.50,
    cache_write_per_million: 18.75,
    output_per_million: 75.00,
    long_context: None,
    off_peak_half_price: false,
};

const CLAUDE_SONNET_4_5: ModelPricing = ModelPricing {
    canonical_id: "claude-sonnet-4.5",
    input_per_million: 3.00,
    cache_read_per_million: 0.30,
    cache_write_per_million: 3.75,
    output_per_million: 15.00,
    long_context: None,
    off_peak_half_price: false,
};

const CLAUDE_HAIKU_4_5: ModelPricing = ModelPricing {
    canonical_id: "claude-haiku-4.5",
    input_per_million: 1.00,
    cache_read_per_million: 0.10,
    cache_write_per_million: 1.25,
    output_per_million: 5.00,
    long_context: None,
    off_peak_half_price: false,
};

const CLAUDE_3_5_HAIKU: ModelPricing = ModelPricing {
    canonical_id: "claude-3.5-haiku",
    input_per_million: 0.80,
    cache_read_per_million: 0.08,
    cache_write_per_million: 1.00,
    output_per_million: 4.00,
    long_context: None,
    off_peak_half_price: false,
};

const CLAUDE_3_HAIKU: ModelPricing = ModelPricing {
    canonical_id: "claude-3-haiku",
    input_per_million: 0.25,
    cache_read_per_million: 0.03,
    cache_write_per_million: 0.30,
    output_per_million: 1.25,
    long_context: None,
    off_peak_half_price: false,
};

// ==================== OpenAI API ====================

const GPT_5_4_PRO: ModelPricing = ModelPricing {
    canonical_id: "gpt-5.4-pro",
    input_per_million: 30.00,
    cache_read_per_million: 30.00,
    cache_write_per_million: 30.00,
    output_per_million: 180.00,
    long_context: Some(LongContextTier {
        threshold_tokens: 272_000,
        input_per_million: 60.00,
        cache_read_per_million: 60.00,
        cache_write_per_million: 60.00,
        output_per_million: 270.00,
    }),
    off_peak_half_price: false,
};

const GPT_5_4_NANO: ModelPricing = ModelPricing {
    canonical_id: "gpt-5.4-nano",
    input_per_million: 0.20,
    cache_read_per_million: 0.02,
    cache_write_per_million: 0.20,
    output_per_million: 1.25,
    long_context: None,
    off_peak_half_price: false,
};

const GPT_5_4_MINI: ModelPricing = ModelPricing {
    canonical_id: "gpt-5.4-mini",
    input_per_million: 0.75,
    cache_read_per_million: 0.075,
    cache_write_per_million: 0.75,
    output_per_million: 4.50,
    long_context: None,
    off_peak_half_price: false,
};

const GPT_5_4: ModelPricing = ModelPricing {
    canonical_id: "gpt-5.4",
    input_per_million: 2.50,
    cache_read_per_million: 0.25,
    cache_write_per_million: 2.50,
    output_per_million: 15.00,
    long_context: Some(LongContextTier {
        threshold_tokens: 272_000,
        input_per_million: 5.00,
        cache_read_per_million: 0.50,
        cache_write_per_million: 5.00,
        output_per_million: 22.50,
    }),
    off_peak_half_price: false,
};

const GPT_5_2_PRO: ModelPricing = ModelPricing {
    canonical_id: "gpt-5.2-pro",
    input_per_million: 21.00,
    cache_read_per_million: 21.00,
    cache_write_per_million: 21.00,
    output_per_million: 168.00,
    long_context: None,
    off_peak_half_price: false,
};

const GPT_5_3_CODEX: ModelPricing = ModelPricing {
    canonical_id: "gpt-5.3-codex",
    input_per_million: 1.75,
    cache_read_per_million: 0.175,
    cache_write_per_million: 1.75,
    output_per_million: 14.00,
    long_context: None,
    off_peak_half_price: false,
};

const GPT_5_PRO: ModelPricing = ModelPricing {
    canonical_id: "gpt-5-pro",
    input_per_million: 15.00,
    cache_read_per_million: 15.00,
    cache_write_per_million: 15.00,
    output_per_million: 120.00,
    long_context: None,
    off_peak_half_price: false,
};

const GPT_5_1_CODEX: ModelPricing = ModelPricing {
    canonical_id: "gpt-5.1-codex",
    input_per_million: 2.50,
    cache_read_per_million: 0.25,
    cache_write_per_million: 2.50,
    output_per_million: 20.00,
    long_context: None,
    off_peak_half_price: false,
};

const GPT_5_NANO: ModelPricing = ModelPricing {
    canonical_id: "gpt-5-nano",
    input_per_million: 0.05,
    cache_read_per_million: 0.005,
    cache_write_per_million: 0.05,
    output_per_million: 0.40,
    long_context: None,
    off_peak_half_price: false,
};

const GPT_5_MINI: ModelPricing = ModelPricing {
    canonical_id: "gpt-5-mini",
    input_per_million: 0.25,
    cache_read_per_million: 0.025,
    cache_write_per_million: 0.25,
    output_per_million: 2.00,
    long_context: None,
    off_peak_half_price: false,
};

const GPT_5: ModelPricing = ModelPricing {
    canonical_id: "gpt-5",
    input_per_million: 1.25,
    cache_read_per_million: 0.125,
    cache_write_per_million: 1.25,
    output_per_million: 10.00,
    long_context: None,
    off_peak_half_price: false,
};

const GPT_4_1_NANO: ModelPricing = ModelPricing {
    canonical_id: "gpt-4.1-nano",
    input_per_million: 0.10,
    cache_read_per_million: 0.025,
    cache_write_per_million: 0.10,
    output_per_million: 0.40,
    long_context: None,
    off_peak_half_price: false,
};

const GPT_4_1_MINI: ModelPricing = ModelPricing {
    canonical_id: "gpt-4.1-mini",
    input_per_million: 0.40,
    cache_read_per_million: 0.10,
    cache_write_per_million: 0.40,
    output_per_million: 1.60,
    long_context: None,
    off_peak_half_price: false,
};

const GPT_4_1: ModelPricing = ModelPricing {
    canonical_id: "gpt-4.1",
    input_per_million: 2.00,
    cache_read_per_million: 0.50,
    cache_write_per_million: 2.00,
    output_per_million: 8.00,
    long_context: None,
    off_peak_half_price: false,
};

const GPT_4O_MINI: ModelPricing = ModelPricing {
    canonical_id: "gpt-4o-mini",
    input_per_million: 0.15,
    cache_read_per_million: 0.075,
    cache_write_per_million: 0.15,
    output_per_million: 0.60,
    long_context: None,
    off_peak_half_price: false,
};

const GPT_4O: ModelPricing = ModelPricing {
    canonical_id: "gpt-4o",
    input_per_million: 2.50,
    cache_read_per_million: 0.50,
    cache_write_per_million: 2.50,
    output_per_million: 10.00,
    long_context: None,
    off_peak_half_price: false,
};

const O4_MINI: ModelPricing = ModelPricing {
    canonical_id: "o4-mini",
    input_per_million: 1.10,
    cache_read_per_million: 0.275,
    cache_write_per_million: 1.10,
    output_per_million: 4.40,
    long_context: None,
    off_peak_half_price: false,
};

const O3_PRO: ModelPricing = ModelPricing {
    canonical_id: "o3-pro",
    input_per_million: 20.00,
    cache_read_per_million: 20.00,
    cache_write_per_million: 20.00,
    output_per_million: 80.00,
    long_context: None,
    off_peak_half_price: false,
};

const O3_MINI: ModelPricing = ModelPricing {
    canonical_id: "o3-mini",
    input_per_million: 1.10,
    cache_read_per_million: 0.55,
    cache_write_per_million: 1.10,
    output_per_million: 4.40,
    long_context: None,
    off_peak_half_price: false,
};

const O3: ModelPricing = ModelPricing {
    canonical_id: "o3",
    input_per_million: 2.00,
    cache_read_per_million: 0.50,
    cache_write_per_million: 2.00,
    output_per_million: 8.00,
    long_context: None,
    off_peak_half_price: false,
};

const O1_MINI: ModelPricing = ModelPricing {
    canonical_id: "o1-mini",
    input_per_million: 1.10,
    cache_read_per_million: 0.55,
    cache_write_per_million: 1.10,
    output_per_million: 4.40,
    long_context: None,
    off_peak_half_price: false,
};

const O1: ModelPricing = ModelPricing {
    canonical_id: "o1",
    input_per_million: 15.00,
    cache_read_per_million: 7.50,
    cache_write_per_million: 15.00,
    output_per_million: 60.00,
    long_context: None,
    off_peak_half_price: false,
};

// ==================== DeepSeek API ====================

const DEEPSEEK_V4_PRO: ModelPricing = ModelPricing {
    canonical_id: "deepseek-v4-pro",
    input_per_million: 1.32,
    cache_read_per_million: 0.044,
    cache_write_per_million: 1.32,
    output_per_million: 3.96,
    long_context: None,
    off_peak_half_price: true,
};

const DEEPSEEK_FLASH: ModelPricing = ModelPricing {
    canonical_id: "deepseek-flash",
    input_per_million: 0.30,
    cache_read_per_million: 0.006,
    cache_write_per_million: 0.30,
    output_per_million: 1.20,
    long_context: None,
    off_peak_half_price: true,
};

/// 归一化日志中的原始模型 ID（剥离常见 provider 前缀，统一小写并将 `_` 转为 `-`）
fn normalize_model_key(raw: &str) -> String {
    let trimmed = raw.trim().to_ascii_lowercase();
    let without_provider = trimmed
        .rsplit_once('/')
        .map(|(_, tail)| tail)
        .unwrap_or(&trimmed);
    without_provider.replace('_', "-")
}

/// 判断是否精确匹配某个短代号或其带 `-` 后缀的变体（如 `neon`、`neon-high`，排除 `my-custom-neon`）
fn matches_exact_codename(key: &str, codename: &str) -> bool {
    key == codename || key.starts_with(&format!("{codename}-"))
}

/// 判断版本号是否匹配 `base` 本身或 `base-<YYYY...>` 日期快照（排除 `o3-mini` / `o3-pro` 等子系列）
fn matches_base_or_dated_snapshot(key: &str, base: &str) -> bool {
    if key == base {
        return true;
    }
    if let Some(rest) = key.strip_prefix(&format!("{base}-")) {
        return rest
            .as_bytes()
            .first()
            .map(|b| b.is_ascii_digit())
            .unwrap_or(false)
            || rest == "latest";
    }
    false
}

/// 按具体程度由高到低匹配模型官方定价；未识别（含 `MODEL_PLACEHOLDER_*` 或第三方蒸馏模型）返回 `None`
pub fn lookup_model_pricing(model: &str) -> Option<&'static ModelPricing> {
    let key = normalize_model_key(model);
    if key.is_empty() || key.starts_with("model-placeholder") {
        return None;
    }

    // 1. DeepSeek 官方系列（明确排除第三方开源蒸馏小模型如 deepseek-r1-distill-*）
    if key.starts_with("deepseek") {
        if key.contains("distill") {
            return None;
        }
        if key.contains("v4-pro")
            || key.contains("v4.pro")
            || key.contains("-pro")
            || key.contains("reasoner")
            || key == "deepseek-r1"
            || key.starts_with("deepseek-r1-")
        {
            return Some(&DEEPSEEK_V4_PRO);
        }
        return Some(&DEEPSEEK_FLASH);
    }

    // 2. Google Gemini 系列（Antigravity 短代号仅允许精确前缀，防止误伤含同词的第三方模型）
    let is_gemini_family = key.starts_with("gemini")
        || matches_exact_codename(&key, "carbon")
        || matches_exact_codename(&key, "argon")
        || matches_exact_codename(&key, "neon")
        || matches_exact_codename(&key, "helium")
        || matches_exact_codename(&key, "hydrogen");
    if is_gemini_family {
        if key.contains("carbon") {
            return Some(&GEMINI_4_CARBON);
        }
        if key.contains("argon") {
            return Some(&GEMINI_4_ARGON);
        }
        if key.contains("neon") {
            return Some(&GEMINI_4_NEON);
        }
        if key.contains("helium") {
            return Some(&GEMINI_4_HELIUM);
        }
        if key.contains("hydrogen") {
            return Some(&GEMINI_4_HYDROGEN);
        }
        if key.contains("3.8") || key.contains("3-8") || key.contains("3.6") || key.contains("3-6")
        {
            return Some(&GEMINI_3_8_FLASH);
        }
        if (key.contains("3.1") || key.contains("3-1")) && key.contains("flash-lite") {
            return Some(&GEMINI_3_1_FLASH_LITE);
        }
        if (key.contains("3.1") || key.contains("3-1") || key.contains("gemini-3"))
            && key.contains("pro")
        {
            return Some(&GEMINI_3_1_PRO);
        }
        if key.contains("gemini-3") && key.contains("flash") {
            return Some(&GEMINI_3_FLASH);
        }
        if (key.contains("2.5") || key.contains("2-5")) && key.contains("flash-lite") {
            return Some(&GEMINI_2_5_FLASH_LITE);
        }
        if (key.contains("2.5") || key.contains("2-5")) && key.contains("flash") {
            return Some(&GEMINI_2_5_FLASH);
        }
        if (key.contains("2.5") || key.contains("2-5")) && key.contains("pro") {
            return Some(&GEMINI_2_5_PRO);
        }
        if (key.contains("2.0") || key.contains("2-0")) && key.contains("flash") {
            return Some(&GEMINI_2_0_FLASH);
        }
    }

    // 3. Anthropic Claude 系列（严格按世代前缀区分 3 / 3.5 / 3.7 / 4 / 4.1 / 4.5+ / 5.5+）
    if key.starts_with("claude") {
        let is_v3_5_or_3_7 = key.contains("3-5")
            || key.contains("3.5")
            || key.contains("3-7")
            || key.contains("3.7");
        let is_v3_0 = !is_v3_5_or_3_7 && (key.starts_with("claude-3-") || key.contains("-3-"));
        let is_v4_5_plus = key.contains("4-5")
            || key.contains("4.5")
            || key.contains("4-6")
            || key.contains("4.6")
            || key.contains("4-7")
            || key.contains("4.7")
            || key.contains("4-8")
            || key.contains("4.8");
        let is_v4_legacy = !is_v4_5_plus
            && !is_v3_5_or_3_7
            && !is_v3_0
            && (key.contains("4-1")
                || key.contains("4.1")
                || key.contains("4-0")
                || key.contains("4.0")
                || key.contains("opus-4")
                || key.contains("sonnet-4")
                || key.contains("haiku-4")
                || key.starts_with("claude-4"));
        let is_v5 = !is_v3_5_or_3_7
            && !is_v3_0
            && !is_v4_5_plus
            && !is_v4_legacy
            && (key.contains("opus-5")
                || key.contains("sonnet-5")
                || key.contains("haiku-5")
                || key.starts_with("claude-5"));

        if key.contains("opus") {
            if is_v5 {
                return Some(&CLAUDE_OPUS_5_5);
            }
            if is_v4_5_plus {
                return Some(&CLAUDE_OPUS_4_5);
            }
            if is_v4_legacy || is_v3_0 || is_v3_5_or_3_7 {
                return Some(&CLAUDE_OPUS_4_LEGACY);
            }
            return Some(&CLAUDE_OPUS_4_5);
        }
        if key.contains("sonnet") {
            if is_v5 {
                return Some(&CLAUDE_SONNET_5_5);
            }
            return Some(&CLAUDE_SONNET_4_5);
        }
        if key.contains("haiku") {
            if is_v5 {
                return Some(&CLAUDE_HAIKU_5_5);
            }
            if is_v4_5_plus {
                return Some(&CLAUDE_HAIKU_4_5);
            }
            if is_v3_5_or_3_7 {
                return Some(&CLAUDE_3_5_HAIKU);
            }
            if is_v3_0 {
                return Some(&CLAUDE_3_HAIKU);
            }
            return Some(&CLAUDE_HAIKU_4_5);
        }
    }

    // 4. OpenAI GPT / o 系列（最具体子档位优先：pro / nano / mini / codex -> 标准档）
    if key.starts_with("gpt-5.4") || key.starts_with("gpt-5-4") {
        if key.contains("-pro") {
            return Some(&GPT_5_4_PRO);
        }
        if key.contains("-nano") {
            return Some(&GPT_5_4_NANO);
        }
        if key.contains("-mini") {
            return Some(&GPT_5_4_MINI);
        }
        return Some(&GPT_5_4);
    }
    if key.starts_with("gpt-5.3") || key.starts_with("gpt-5-3") {
        return Some(&GPT_5_3_CODEX);
    }
    if key.starts_with("gpt-5.2") || key.starts_with("gpt-5-2") {
        if key.contains("-pro") {
            return Some(&GPT_5_2_PRO);
        }
        return Some(&GPT_5_3_CODEX);
    }
    if key.starts_with("gpt-5.1") || key.starts_with("gpt-5-1") {
        if key.contains("-nano") {
            return Some(&GPT_5_NANO);
        }
        if key.contains("-mini") {
            return Some(&GPT_5_MINI);
        }
        if key.contains("-codex") {
            return Some(&GPT_5_1_CODEX);
        }
        return Some(&GPT_5);
    }
    if key.starts_with("gpt-5") {
        if key.contains("-pro") {
            return Some(&GPT_5_PRO);
        }
        if key.contains("-nano") {
            return Some(&GPT_5_NANO);
        }
        if key.contains("-mini") {
            return Some(&GPT_5_MINI);
        }
        return Some(&GPT_5);
    }
    if key.starts_with("gpt-4.1") || key.starts_with("gpt-4-1") {
        if key.contains("-nano") {
            return Some(&GPT_4_1_NANO);
        }
        if key.contains("-mini") {
            return Some(&GPT_4_1_MINI);
        }
        return Some(&GPT_4_1);
    }
    if key.starts_with("gpt-4o") {
        if key.contains("-mini") {
            return Some(&GPT_4O_MINI);
        }
        return Some(&GPT_4O);
    }
    if key == "o4-mini" || key.starts_with("o4-mini-") {
        return Some(&O4_MINI);
    }
    if key == "o3-pro" || key.starts_with("o3-pro-") {
        return Some(&O3_PRO);
    }
    if key == "o3-mini" || key.starts_with("o3-mini-") {
        return Some(&O3_MINI);
    }
    if matches_base_or_dated_snapshot(&key, "o3") {
        return Some(&O3);
    }
    if key == "o1-mini" || key.starts_with("o1-mini-") {
        return Some(&O1_MINI);
    }
    if matches_base_or_dated_snapshot(&key, "o1") {
        return Some(&O1);
    }

    None
}

/// 三端默认主力兜底定价（当日志缺失 model 或遇到未知模型/占位符时使用）
pub fn default_pricing_for_harness(harness: &str) -> &'static ModelPricing {
    match harness {
        "codex" => &GPT_5_3_CODEX,
        "deepseek" => &DEEPSEEK_FLASH,
        _ => &GEMINI_4_NEON,
    }
}

/// 综合解析单条记录生效的官方定价（优先真实 model，未命中则按所属端兜底）
pub fn resolve_pricing(harness: &str, model: Option<&str>) -> &'static ModelPricing {
    model
        .and_then(lookup_model_pricing)
        .unwrap_or_else(|| default_pricing_for_harness(harness))
}

/// 判断给定 UTC 毫秒时间戳是否处于 DeepSeek 官方高峰时段：
/// 周一至周五 UTC 01:00–04:00 与 06:00–10:00（北京时间 09:00–12:00 与 14:00–18:00）；
/// 其余时段与周末为空闲时段（5 折）。
/// 注：仅依据工作日/周末判定，未内置每年变动的中国法定节假日与周末调休表。
pub fn is_deepseek_peak_utc(ts_ms: i64) -> bool {
    let Some(dt) = Utc.timestamp_millis_opt(ts_ms).single() else {
        return true;
    };
    match dt.weekday() {
        Weekday::Sat | Weekday::Sun => false,
        _ => {
            let h = dt.hour();
            (1..4).contains(&h) || (6..10).contains(&h)
        }
    }
}

/// 计算单步记录的真实估算 API 费用（单位：USD）
pub fn calculate_step_cost_usd(
    harness: &str,
    model: Option<&str>,
    ts_ms: i64,
    input_tokens: Option<u64>,
    cache_read_tokens: Option<u64>,
    cache_write_tokens: Option<u64>,
    output_tokens: Option<u64>,
) -> Option<f64> {
    if input_tokens.is_none()
        && cache_read_tokens.is_none()
        && cache_write_tokens.is_none()
        && output_tokens.is_none()
    {
        return None;
    }

    let pricing = resolve_pricing(harness, model);
    let input = input_tokens.unwrap_or(0);
    let cache_read = cache_read_tokens.unwrap_or(0);
    let cache_write = cache_write_tokens.unwrap_or(0);
    let output = output_tokens.unwrap_or(0);

    // 单步总输入上下文用于判断是否触发超长上下文阶梯价
    let total_input_context = input
        .saturating_add(cache_read)
        .saturating_add(cache_write);
    let (in_rate, read_rate, write_rate, out_rate) = match pricing.long_context {
        Some(tier) if total_input_context > tier.threshold_tokens => (
            tier.input_per_million,
            tier.cache_read_per_million,
            tier.cache_write_per_million,
            tier.output_per_million,
        ),
        _ => (
            pricing.input_per_million,
            pricing.cache_read_per_million,
            pricing.cache_write_per_million,
            pricing.output_per_million,
        ),
    };

    let multiplier = if pricing.off_peak_half_price && !is_deepseek_peak_utc(ts_ms) {
        0.5
    } else {
        1.0
    };

    let raw = ((input as f64) * in_rate
        + (cache_read as f64) * read_rate
        + (cache_write as f64) * write_rate
        + (output as f64) * out_rate)
        * multiplier
        / 1_000_000.0;

    if raw.is_finite() && raw >= 0.0 {
        Some(raw)
    } else {
        None
    }
}
