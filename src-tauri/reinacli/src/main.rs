mod arguments;

use clap::Parser;
use reinacli::{Response, send_request};
use std::process::ExitCode;

fn main() -> ExitCode {
    let arguments = arguments::Arguments::parse();
    if let Err(error) = reina_path::initialize_environment(
        reina_path::RuntimeEnvironment::from_development(arguments.dev),
    ) {
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    let result = arguments.request().and_then(send_request);
    match result {
        Ok(Response::Ok { data }) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&data).expect("JSON 值可序列化")
            );
            ExitCode::SUCCESS
        }
        Ok(error @ Response::Error { .. }) => {
            eprintln!("{}", serde_json::to_string(&error).expect("错误可序列化"));
            ExitCode::FAILURE
        }
        Err(message) => {
            eprintln!(
                "{}",
                serde_json::json!({ "status": "error", "code": "client_error", "message": message })
            );
            ExitCode::FAILURE
        }
    }
}
