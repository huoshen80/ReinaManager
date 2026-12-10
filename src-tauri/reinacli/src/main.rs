mod arguments;
mod output;

use clap::Parser;
use reinacli::{Response, send_request};
use std::process::ExitCode;

fn main() -> ExitCode {
    let raw = std::env::args_os().collect::<Vec<_>>();
    let json = raw
        .iter()
        .take_while(|arg| *arg != "--")
        .any(|arg| arg == "--json");
    let arguments = match arguments::Arguments::try_parse_from(raw) {
        Ok(arguments) => arguments,
        Err(error) if json && error.use_stderr() => {
            eprintln!(
                "{}",
                output::error(true, "argument_error", &error.to_string())
            );
            return ExitCode::from(2);
        }
        Err(error) => error.exit(),
    };
    let json = arguments.json;
    if let Err(error) = reina_path::initialize_environment(
        reina_path::RuntimeEnvironment::from_development(arguments.dev),
    ) {
        eprintln!("{}", output::error(json, "client_error", error));
        return ExitCode::FAILURE;
    }
    let request = match arguments.request() {
        Ok(request) => request,
        Err(message) => {
            eprintln!("{}", output::error(json, "client_error", &message));
            return ExitCode::FAILURE;
        }
    };
    let format = output::formatter(&request);
    let result = send_request(request);
    match result {
        Ok(Response::Ok { data }) => {
            println!(
                "{}",
                if json {
                    serde_json::to_string_pretty(&data).expect("JSON 值可序列化")
                } else {
                    format(&data)
                }
            );
            if data
                .get("failed")
                .and_then(serde_json::Value::as_u64)
                .is_some_and(|failed| failed > 0)
            {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            }
        }
        Ok(Response::Error { code, message }) => {
            eprintln!("{}", output::error(json, &code, &message));
            ExitCode::FAILURE
        }
        Err(message) => {
            eprintln!("{}", output::error(json, "client_error", &message));
            ExitCode::FAILURE
        }
    }
}
