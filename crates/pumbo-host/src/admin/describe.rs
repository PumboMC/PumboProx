//! Metrics in Prometheus text, config validation and redaction, the description as JSON.

use std::collections::BTreeMap;
use std::sync::Mutex;

use serde_json::{Value, json};

use crate::HostInner;
use crate::actor::PluginSlot;
use crate::schema;
use crate::wit::admin::{MetricKind, ParamKind, PluginDescription};

/// Series per plugin (label combinations).
const MAX_SERIES: usize = 1000;

#[derive(Debug, Clone, Copy)]
enum Series {
    Counter(f64),
    Gauge(f64),
    Histogram { count: u64, sum: f64 },
}

type SeriesKey = (String, String, Vec<(String, String)>);

#[derive(Debug, Default)]
pub(crate) struct Metrics {
    series: Mutex<BTreeMap<SeriesKey, Series>>,
}

fn prom_name(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect()
}

fn prom_label(v: &str) -> String {
    v.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

impl HostInner {
    /// A metric update from a plugin; only metrics from its description.
    pub(crate) fn metric(
        &self,
        slot: &PluginSlot,
        name: &str,
        kind: MetricKind,
        value: f64,
        mut labels: Vec<(String, String)>,
    ) -> Result<(), String> {
        let desc = slot.description().ok_or("no description yet")?;
        let m = desc
            .metrics
            .iter()
            .find(|m| m.name == name)
            .ok_or_else(|| format!("metric {name} is not declared in the description"))?;
        if m.kind != kind {
            return Err(format!("metric {name} is a {:?}", m.kind));
        }
        if let Some((k, _)) = labels.iter().find(|(k, _)| !m.labels.contains(k)) {
            return Err(format!("label {k} is not declared for {name}"));
        }
        if !value.is_finite() || (kind == MetricKind::Counter && value < 0.0) {
            return Err("invalid value".into());
        }
        labels.sort();
        let key = (slot.id.clone(), name.to_string(), labels);
        let mut series = self.metrics.series.lock().map_err(|_| "metrics poisoned")?;
        if !series.contains_key(&key)
            && series.keys().filter(|(p, _, _)| *p == slot.id).count() >= MAX_SERIES
        {
            return Err(format!("more than {MAX_SERIES} series"));
        }
        let e = series.entry(key).or_insert(match kind {
            MetricKind::Counter => Series::Counter(0.0),
            MetricKind::Gauge => Series::Gauge(0.0),
            MetricKind::Histogram => Series::Histogram { count: 0, sum: 0.0 },
        });
        match e {
            Series::Counter(c) => *c += value,
            Series::Gauge(g) => *g = value,
            Series::Histogram { count, sum } => {
                *count += 1;
                *sum += value;
            }
        }
        Ok(())
    }

    /// Plugin metrics in Prometheus text format, `pumbo_plugin_<id>_<name>`;
    /// histograms as count and sum.
    pub(crate) fn render_metrics(&self) -> String {
        let mut out = String::new();
        let Ok(series) = self.metrics.series.lock() else {
            return out;
        };
        let mut last = String::new();
        for ((plugin, name, labels), s) in series.iter() {
            let base = format!("pumbo_plugin_{}_{}", prom_name(plugin), prom_name(name));
            let l: Vec<String> = labels
                .iter()
                .map(|(k, v)| format!("{}=\"{}\"", prom_name(k), prom_label(v)))
                .collect();
            let l = if l.is_empty() {
                String::new()
            } else {
                format!("{{{}}}", l.join(","))
            };
            let (kind, lines) = match s {
                Series::Counter(v) => ("counter", vec![format!("{base}{l} {v}")]),
                Series::Gauge(v) => ("gauge", vec![format!("{base}{l} {v}")]),
                Series::Histogram { count, sum } => (
                    "summary",
                    vec![
                        format!("{base}_count{l} {count}"),
                        format!("{base}_sum{l} {sum}"),
                    ],
                ),
            };
            if base != last {
                out.push_str(&format!("# TYPE {base} {kind}\n"));
                last = base;
            }
            for line in lines {
                out.push_str(&line);
                out.push('\n');
            }
        }
        let dropped = self
            .services
            .bus_dropped
            .load(std::sync::atomic::Ordering::Relaxed);
        out.push_str(&format!(
            "# TYPE pumbo_bus_dropped_total counter\npumbo_bus_dropped_total {dropped}\n"
        ));
        out.push_str("# TYPE pumbo_virtual_inputs_dropped_total counter\n");
        for slot in self.plugins.values() {
            let n = slot
                .inputs_dropped
                .load(std::sync::atomic::Ordering::Relaxed);
            out.push_str(&format!(
                "pumbo_virtual_inputs_dropped_total{{plugin=\"{}\"}} {n}\n",
                prom_label(&slot.id)
            ));
        }
        out
    }

    /// Validates the config files of a plugin against its schema.
    pub(crate) fn validate_config(&self, slot: &PluginSlot) -> Result<(), String> {
        let schema = slot
            .description()
            .map(|d| d.config_schema.clone())
            .unwrap_or_default();
        let dir = self.cfg.plugins.config_dir(&slot.id);
        // Before the first start (`check-config`) the default `config.yml`
        // is not written yet: the one built into the plugin counts.
        let default = if dir.join("config.yml").exists() {
            None
        } else {
            std::fs::read(&slot.wasm).ok().and_then(|wasm| {
                crate::manifest::embedded(&wasm, crate::manifest::CONFIG_SECTION)
                    .map(|c| String::from_utf8_lossy(c).into_owned())
            })
        };
        schema::validate_dir(&schema, &dir, default.as_deref())
    }

    /// The global config of a plugin with secret fields hidden.
    pub(crate) fn config_view(&self, slot: &PluginSlot) -> Result<Value, String> {
        let path = self.cfg.plugins.config_dir(&slot.id).join("config.yml");
        let mut v = Value::Object(schema::read_table(&path)?.unwrap_or_default());
        let s = slot
            .description()
            .map(|d| d.config_schema.clone())
            .unwrap_or_default();
        schema::redact(&s, &mut v);
        Ok(v)
    }
}

fn kind_name(k: ParamKind) -> &'static str {
    match k {
        ParamKind::Text => "text",
        ParamKind::Integer => "integer",
        ParamKind::Number => "number",
        ParamKind::Boolean => "boolean",
        ParamKind::Duration => "duration",
        ParamKind::Player => "player",
        ParamKind::Uuid => "uuid",
        ParamKind::Server => "server",
        ParamKind::Ip => "ip",
        ParamKind::Choice => "choice",
    }
}

/// The description as JSON (for `pumboprox describe <id> --json` and tools).
pub fn description_json(slot: &PluginSlot, d: &PluginDescription) -> Value {
    let m = &slot.manifest;
    json!({
        "id": m.id,
        "version": m.version,
        "api": m.api,
        "short-name": m.short_name,
        "permissions": m.permissions.iter().map(|p| json!({"node": p.node, "default": p.default, "description": p.description})).collect::<Vec<_>>(),
        "config-schema": serde_json::from_str::<Value>(&d.config_schema).unwrap_or(Value::Null),
        "actions": d.actions.iter().map(|a| json!({
            "name": a.name,
            "permission": a.permission,
            "dangerous": a.dangerous,
            "sensitive": a.sensitive,
            "description-key": a.description_key,
            "params": a.params.iter().map(|p| json!({
                "name": p.name, "kind": kind_name(p.kind), "required": p.required,
                "choices": p.choices, "description-key": p.description_key,
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "metrics": d.metrics.iter().map(|x| json!({
            "name": x.name,
            "kind": match x.kind { MetricKind::Counter => "counter", MetricKind::Gauge => "gauge", MetricKind::Histogram => "histogram" },
            "unit": x.unit, "labels": x.labels, "description-key": x.description_key,
        })).collect::<Vec<_>>(),
        "topics": d.topics.iter().map(|t| json!({
            "topic": t.topic,
            "payload-schema": serde_json::from_str::<Value>(&t.payload_schema).unwrap_or(Value::Null),
            "description-key": t.description_key,
        })).collect::<Vec<_>>(),
    })
}
