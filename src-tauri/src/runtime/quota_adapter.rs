use crate::runtime::cdp_quota::{CdpQuotaReader, CdpReadSample};
use chrono::Utc;
use serde::Serialize;

pub fn compute_budget_remaining_percent(used_tokens: u64, daily_budget: u64) -> Option<f64> {
    if daily_budget == 0 {
        return None;
    }
    let ratio = 1.0 - (used_tokens as f64 / daily_budget as f64);
    let pct = (ratio * 100.0).clamp(0.0, 100.0);
    Some((pct * 10.0).round() / 10.0)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaWindowSnapshot {
    pub five_hour: Option<f64>,
    pub weekly: Option<f64>,
    pub fetched_at: Option<i64>,
    pub observed_at: Option<i64>,
    pub online: bool,
    pub cached: bool,
    pub stale: bool,
    pub source: String,
    pub source_name: String,
    pub model1_label: String,
    pub model2_label: String,
    pub models: Vec<serde_json::Value>,
}

impl QuotaWindowSnapshot {
    /// 比较对前端展示与状态机有意义的业务字段（忽略纯心跳时间戳 observed_at / fetched_at）
    pub fn same_business_state(&self, other: &Self) -> bool {
        self.five_hour == other.five_hour
            && self.weekly == other.weekly
            && self.online == other.online
            && self.cached == other.cached
            && self.stale == other.stale
            && self.source == other.source
            && self.source_name == other.source_name
            && self.model1_label == other.model1_label
            && self.model2_label == other.model2_label
    }
}

impl Default for QuotaWindowSnapshot {
    fn default() -> Self {
        Self {
            five_hour: None,
            weekly: None,
            fetched_at: None,
            observed_at: None,
            online: false,
            cached: false,
            stale: false,
            source: "readonly".to_string(),
            source_name: "纯本地只读日志".to_string(),
            model1_label: "5 小时".to_string(),
            model2_label: "1 周".to_string(),
            models: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManualRefreshResult {
    pub ok: bool,
    pub source: String,
    pub message: String,
}

#[derive(Default)]
pub struct HybridQuotaAdapter {
    reader: CdpQuotaReader,
    pub snapshot: QuotaWindowSnapshot,
    sample_at: Option<i64>,
}

impl HybridQuotaAdapter {
    fn apply_sample(&mut self, res: &CdpReadSample, now_ms: i64) {
        if !res.connected {
            self.snapshot.online = false;
            self.snapshot.cached = self.sample_at.is_some();
            self.snapshot.stale = self
                .sample_at
                .map(|t| now_ms.saturating_sub(t) >= 300_000)
                .unwrap_or(false);
            self.snapshot.source = if self.sample_at.is_some() {
                "cdp".to_string()
            } else {
                "readonly".to_string()
            };
            self.snapshot.source_name = if self.sample_at.is_some() {
                "Antigravity CDP（缓存）".to_string()
            } else {
                "纯本地只读日志".to_string()
            };
            return;
        }

        if res.cache_available && (res.five_hour.is_some() || res.weekly.is_some()) {
            self.sample_at = Some(now_ms);
            self.snapshot = QuotaWindowSnapshot {
                five_hour: res.five_hour,
                weekly: res.weekly,
                fetched_at: res.fetched_at.or(Some(now_ms)),
                observed_at: Some(now_ms),
                online: true,
                cached: false,
                stale: false,
                source: "cdp".to_string(),
                source_name: "Antigravity CDP".to_string(),
                model1_label: "5 小时".to_string(),
                model2_label: "1 周".to_string(),
                models: Vec::new(),
            };
            return;
        }

        self.snapshot.online = true;
        self.snapshot.cached = self.sample_at.is_some();
        self.snapshot.stale = self
            .sample_at
            .map(|t| now_ms.saturating_sub(t) >= 300_000)
            .unwrap_or(false);
        self.snapshot.source = "cdp".to_string();
        self.snapshot.source_name = "Antigravity CDP（待刷新 Models）".to_string();
    }

    pub fn mark_offline(&mut self) -> QuotaWindowSnapshot {
        let now_ms = Utc::now().timestamp_millis();
        self.reader.close();
        let sample = CdpReadSample::default();
        self.apply_sample(&sample, now_ms);
        self.snapshot.clone()
    }

    pub fn tick(&mut self, cdp_enabled: bool, cdp_port: u16) -> QuotaWindowSnapshot {
        let now_ms = Utc::now().timestamp_millis();
        if !cdp_enabled {
            self.reader.close();
            self.sample_at = None;
            self.snapshot = QuotaWindowSnapshot {
                observed_at: Some(now_ms),
                ..QuotaWindowSnapshot::default()
            };
            return self.snapshot.clone();
        }
        let sample = self.reader.read_quota(cdp_port);
        self.apply_sample(&sample, now_ms);
        self.snapshot.clone()
    }

    pub fn trigger_manual_refresh(
        &mut self,
        cdp_enabled: bool,
        cdp_port: u16,
        lang: crate::runtime::i18n::UiLang,
    ) -> ManualRefreshResult {
        use crate::runtime::i18n;
        let now_ms = Utc::now().timestamp_millis();
        if !cdp_enabled {
            self.tick(false, cdp_port);
            return ManualRefreshResult {
                ok: true,
                source: "readonly".to_string(),
                message: i18n::quota_refresh_cdp_disabled(lang).to_string(),
            };
        }
        let res = self.reader.warm_models_cache_and_read(cdp_port);
        self.apply_sample(&res, now_ms);

        if res.connected && res.cache_available && (res.five_hour.is_some() || res.weekly.is_some())
        {
            let h5 = res
                .five_hour
                .map(|v| format!("{v}%"))
                .unwrap_or_else(|| "—".to_string());
            let w1 = res
                .weekly
                .map(|v| format!("{v}%"))
                .unwrap_or_else(|| "—".to_string());
            return ManualRefreshResult {
                ok: true,
                source: "cdp".to_string(),
                message: i18n::quota_refresh_cdp_synced(lang, &h5, &w1),
            };
        }
        if res.connected {
            return ManualRefreshResult {
                ok: true,
                source: "cdp".to_string(),
                message: i18n::quota_refresh_cdp_connected_no_cache(lang).to_string(),
            };
        }
        ManualRefreshResult {
            ok: true,
            source: "readonly".to_string(),
            message: i18n::quota_refresh_cdp_offline(lang, cdp_port),
        }
    }
}
