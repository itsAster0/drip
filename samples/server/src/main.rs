use drip_server_sample::*;

fn main() -> std::process::ExitCode {
    serve(&[
        &logins,
        &previews,
        &plans,
        &counts,
        &stop_bad,
        &switches,
        &dashboard,
        &webhooks,
        &outside_logins,
        &outside_looks,
    ])
}
