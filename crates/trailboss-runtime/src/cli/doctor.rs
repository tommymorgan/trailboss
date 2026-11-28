//! Read-only health check. It compares this program with the running server
//! and reports outdated agent reporters and shipped plugins; it changes nothing.
use crate::api::schema::{
    InstalledPluginInfo, Method, PluginListParams, Request, ResponseResult, SuccessResponse,
};

pub(super) fn run_doctor_command(args: &[String]) -> std::io::Result<i32> {
    if !args.is_empty() {
        eprintln!("usage: trailboss doctor");
        return Ok(2);
    }
    let Some(server_found) = check_server()? else {
        println!("server is not running; plugins were not checked");
        check_reporters();
        return Ok(1);
    };
    let reporters_found = check_reporters();
    let plugins_found = check_plugins()?;
    Ok(i32::from(server_found || reporters_found || plugins_found))
}

/// Compares this program with the running server. Returns whether it found
/// something to fix, or `None` when no server is running.
fn check_server() -> std::io::Result<Option<bool>> {
    let status = match super::target::server_status(&super::target::api_client()?) {
        Ok(status) => status,
        Err(crate::api::client::ApiClientError::Io(err))
            if !super::target::is_remote() && super::server_not_running_error(&err) =>
        {
            return Ok(None);
        }
        Err(err) => return Err(super::api_client_error_to_io(err)),
    };
    if let (Some(server), Some(client)) = (
        status.build_identity.as_deref(),
        crate::build_info::build_identity(),
    ) {
        if server == client {
            println!("client and server: ok");
            return Ok(Some(false));
        }
        println!("server and this program are different builds");
        println!("fix: trailboss server live-handoff");
        return Ok(Some(true));
    }
    println!("server build could not be identified; compared version strings only");
    if status.version.as_deref() == Some(crate::build_info::version().as_str()) {
        println!("client and server: ok");
        return Ok(Some(false));
    }
    println!("server and this program are different versions");
    println!("fix: trailboss server live-handoff");
    Ok(Some(true))
}

/// Reports outdated installed agent reporters. Returns whether any were found.
fn check_reporters() -> bool {
    let outdated = crate::integration::outdated_installed_integrations();
    if outdated.is_empty() {
        println!("agent reporters: ok");
    }
    for reporter in &outdated {
        let name = crate::integration::integration_target_name(reporter.target);
        println!("{name} reporter is outdated");
        println!(
            "fix: trailboss integration install {}",
            crate::integration::integration_target_label(reporter.target)
        );
        println!("running {name} agents load the new reporter only after they restart");
    }
    !outdated.is_empty()
}

/// Reports outdated shipped plugins. Returns whether any were found.
fn check_plugins() -> std::io::Result<bool> {
    let response = super::send_request(&Request {
        id: "cli:doctor".into(),
        method: Method::PluginList(PluginListParams { plugin_id: None }),
    })?;
    if response.get("error").is_some() {
        super::print_response(&response)?;
        return Ok(true);
    }
    let parsed: SuccessResponse =
        serde_json::from_value(response).map_err(std::io::Error::other)?;
    let ResponseResult::PluginList { mut plugins } = parsed.result else {
        return Err(std::io::Error::other("expected plugin_list response"));
    };
    plugins.sort_by(|a, b| a.plugin_id.cmp(&b.plugin_id));
    let outdated = outdated_shipped_plugins(&plugins);
    if outdated.is_empty() {
        println!("plugins: ok");
    }
    for plugin in &outdated {
        let root = std::path::Path::new(&plugin.plugin_root);
        let out = root.parent().unwrap_or(root);
        println!("{} plugin is outdated", plugin.name);
        println!(
            "fix: rebuild {} with scripts/build-plugins --out {}",
            root.display(),
            out.display()
        );
    }
    Ok(!outdated.is_empty())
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
