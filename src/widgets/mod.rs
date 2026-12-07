//! The widget registry: layout `type` names to constructors.

use std::sync::Arc;

use crate::widget::{Opts, Widget};

pub mod agents;
pub mod ai_usage;
pub mod burn;
pub mod clock;
pub mod cpu;
pub mod gpu;
pub mod memory;
pub mod weather;

pub const KINDS: [&str; 11] = [
    "agents",
    "ai_usage",
    "burn",
    "clock",
    "clock_weather",
    "cpu",
    "forecast",
    "gpu",
    "memory",
    "network",
    "weather",
];

/// Make a widget. `partner` is the time card an `align = "time"` clock_weather matches;
/// `sources` are the cpu/gpu widgets made so far (for the agents' graphs).
pub fn make(
    kind: &str,
    opts: Opts,
    partner: Option<(Opts, i32, i32)>,
    _sources: Vec<(String, Arc<dyn Widget>)>,
    sample: bool,
) -> Result<Arc<dyn Widget>, String> {
    Ok(match kind {
        "clock" => Arc::new(clock::Clock::new(opts)?),
        "clock_weather" => Arc::new(clock::ClockWeather::new(opts, partner)?),
        "weather" => Arc::new(weather::Weather::new(opts)?),
        "forecast" => Arc::new(weather::Forecast::new(opts)?),
        "cpu" => Arc::new(cpu::Cpu::new(opts)?),
        "gpu" => Arc::new(gpu::Gpu::new(opts, sample)?),
        "memory" => Arc::new(memory::Memory::new(opts)?),
        "network" => Arc::new(memory::Network::new(opts)?),
        "ai_usage" => Arc::new(ai_usage::AiUsage::new(opts)?),
        "agents" => Arc::new(agents::Agents::new(opts)?),
        "burn" => Arc::new(burn::Burn::new(opts)?),
        other => return Err(format!("unknown widget type {other:?}")),
    })
}

/// Hand widgets that show CPU/GPU history the widgets that keep it.
pub fn bind_history(widget: &Arc<dyn Widget>, sources: &[(String, Arc<dyn Widget>)]) {
    if let Some(agents) = widget.as_any().downcast_ref::<agents::Agents>() {
        agents.bind_history_sources(sources);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_constructs_every_declared_kind_and_rejects_unknown() {
        for kind in KINDS {
            let w = make(kind, Opts::default(), None, Vec::new(), true).unwrap();
            assert_eq!(w.kind(), kind);
        }
        assert!(make("nonexistent_widget", Opts::default(), None, Vec::new(), true).is_err());
    }
}
