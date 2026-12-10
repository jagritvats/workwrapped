pub mod archetype;
pub mod cli;
pub mod collectors;
pub mod demo;
pub mod html;
pub mod links;
pub mod loader;
pub mod model;
pub mod scrub;
pub mod summary;
pub mod text;

pub use collectors::{
    collect_wrapped_report, collect_wrapped_report_with_progress, ActId, ScanEvent,
};
pub use demo::build_demo_report;
pub use html::render_html;
pub use model::{EnabledActs, ScanConfig, WrappedReport};
pub use summary::render_summary;
