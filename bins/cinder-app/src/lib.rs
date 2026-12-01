pub fn run_cinder_entry() -> anyhow::Result<()> {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| {
                    "cinder_gui=info,harness_core=info,harness_models=info,harness_providers=info"
                        .into()
                }),
        )
        .try_init();

    let args: Vec<String> = std::env::args().collect();
    let open_stage = args.iter().any(|a| a == "--open-stage");
    let open_graph = args.iter().any(|a| a == "--open-graph");
    let open_settings = args.iter().any(|a| a == "--open-settings");
    let open_memory = args.iter().any(|a| a == "--open-memory");
    let open_automations = args.iter().any(|a| a == "--open-automations");
    let open_forge = args.iter().any(|a| a == "--open-forge");
    let open_customizations = args.iter().any(|a| a == "--open-customizations");
    let mut screenshot_out: Option<std::path::PathBuf> = None;
    let mut open_file: Option<String> = None;
    let mut demo_state: Option<String> = None;
    let mut theme_override: Option<String> = None;
    for pair in args.windows(2) {
        if pair[0] == "--screenshot" {
            screenshot_out = Some(std::path::PathBuf::from(&pair[1]));
        } else if pair[0] == "--open-file" {
            open_file = Some(pair[1].clone());
        } else if pair[0] == "--demo-state" {
            demo_state = Some(pair[1].clone());
        } else if pair[0] == "--theme" {
            theme_override = Some(pair[1].clone());
        }
    }

    cinder_gui::run_native_cinder_with_launch(cinder_gui::CinderLaunchOptions {
        screenshot_out,
        open_stage,
        open_graph,
        open_file,
        open_settings,
        open_memory,
        open_automations,
        open_forge,
        open_customizations,
        demo_state,
        theme_override,
    })
}
