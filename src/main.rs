#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use rune::{App, AppSpec, CpuFirst};

fn main() {
    rune::leave_preferences_to_app();
    let spec = AppSpec {
        min_size: Some((640.0, 420.0)),
        setup: Some(marklight::app::setup),
        poll: Some(marklight::app::poll),
        on_key: Some(marklight::ui::handle_key),
        ..AppSpec::new(
            "Marklight",
            (1180.0, 760.0),
            marklight::app::initial_state,
            marklight::ui::render_app,
        )
    };
    App::new(spec)
        .cpu_first(CpuFirst::Only)
        .pipeline_cache(false)
        .frame_latency(1)
        .task_pool_keep_threads(0)
        .release_gpu_when_closed()
        .on_close_request(marklight::app::on_close_request)
        .on_quit_request(marklight::app::on_quit_request)
        .run();
}
