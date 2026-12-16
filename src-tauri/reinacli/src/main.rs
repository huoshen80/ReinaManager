mod arguments;
mod client;
mod compose;
mod guide;
mod output;

use client::send_request;
use reinacli::Response;
use std::io::IsTerminal;
use std::process::ExitCode;

fn main() -> ExitCode {
    let raw = std::env::args_os().collect::<Vec<_>>();
    let json = raw
        .iter()
        .take_while(|arg| *arg != "--")
        .any(|arg| arg == "--json");
    let arguments = match arguments::Arguments::parse_cli(raw) {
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
    let dev = arguments.dev;
    let request = match arguments.into_action() {
        Ok(arguments::Action::Request(request)) => request,
        Ok(arguments::Action::Local(text)) => {
            println!(
                "{}",
                if json {
                    output::json_text(text, std::io::stdout().is_terminal())
                } else {
                    text
                }
            );
            return ExitCode::SUCCESS;
        }
        Err(message) => {
            eprintln!("{}", output::error(json, "client_error", &message));
            return ExitCode::FAILURE;
        }
    };
    if let Err(error) =
        reina_path::initialize_environment(reina_path::RuntimeEnvironment::from_development(dev))
    {
        eprintln!("{}", output::error(json, "client_error", error));
        return ExitCode::FAILURE;
    }
    let format = output::formatter(&request);
    let result = send_request(request);
    match result {
        Ok(Response::Ok { data }) => {
            println!(
                "{}",
                if json {
                    output::json_text(
                        serde_json::to_string_pretty(&data).expect("JSON 值可序列化"),
                        std::io::stdout().is_terminal(),
                    )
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
