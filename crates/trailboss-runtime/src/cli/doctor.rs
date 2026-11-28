//! Read-only health check. It reports outdated shipped plugins and changes nothing.
use crate::api::schema::{
    InstalledPluginInfo, Method, PluginListParams, Request, ResponseResult, SuccessResponse,
};

pub(super) fn run_doctor_command(args: &[String]) -> std::io::Result<i32> {
    if !args.is_empty() {
        eprintln!("usage: trailboss doctor");
        return Ok(2);
    }
    let response = super::send_request(&Request {
        id: "cli:doctor".into(),
        method: Method::PluginList(PluginListParams { plugin_id: None }),
    })?;
    if response.get("error").is_some() {
        return super::print_response(&response);
    }
    let parsed: SuccessResponse =
        serde_json::from_value(response).map_err(std::io::Error::other)?;
    let ResponseResult::PluginList { mut plugins } = parsed.result else {
        return Err(std::io::Error::other("expected plugin_list response"));
    };
    plugins.sort_by(|a, b| a.plugin_id.cmp(&b.plugin_id));
    let outdated = outdated_shipped_plugins(&plugins);
    for plugin in &outdated {
        println!("{} plugin is outdated", plugin.name);
    }
    Ok(i32::from(!outdated.is_empty()))
}

/// Probe every listed plugin at once, through the stream entries Core starts;
/// only enabled shipped plugins are probed.
pub(super) fn outdated_shipped_plugins(
    plugins: &[InstalledPluginInfo],
) -> Vec<&InstalledPluginInfo> {
    std::thread::scope(|scope| {
        let probes: Vec<_> = plugins
            .iter()
            .map(|plugin| {
                scope.spawn(move || {
                    crate::app::stream_ui_ids(plugin)
                        .iter()
                        .any(|ui_id| crate::plugin_revision::is_outdated(plugin, ui_id))
                        .then_some(plugin)
                })
            })
            .collect();
        probes
            .into_iter()
            .filter_map(|probe| probe.join().ok().flatten())
            .collect()
    })
}
