use anyhow::{Result, ensure};
use serde_json::{Value, json};
use skydive_platform::{Inspection, Platform};
use std::io::{BufRead, Write};

const VERSION: &str = "2025-03-26";

pub fn serve(platform: &dyn Platform, window: &str) -> Result<()> {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    serve_stdio(stdin.lock(), stdout.lock(), |request| {
        handle(request, || {
            platform
                .observe(window, false)
                .and_then(|observation| Ok(serde_json::to_value(Inspection::from(observation))?))
        })
    })
}

fn serve_stdio(
    mut input: impl BufRead,
    mut output: impl Write,
    mut dispatch: impl FnMut(Value) -> Option<Value>,
) -> Result<()> {
    const MAX_MESSAGE: u64 = 16 * 1024;
    loop {
        let mut line = Vec::new();
        let len = std::io::Read::take(&mut input, MAX_MESSAGE + 1).read_until(b'\n', &mut line)?;
        if len == 0 {
            return Ok(());
        }
        ensure!(
            len as u64 <= MAX_MESSAGE,
            "MCP message exceeds the stdio limit"
        );
        let response = match serde_json::from_slice(&line) {
            Ok(request) => dispatch(request),
            Err(_) => Some(error(Value::Null, -32700, "Parse error")),
        };
        if let Some(response) = response {
            serde_json::to_writer(&mut output, &response)?;
            writeln!(output)?;
            output.flush()?;
        }
    }
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn handle(request: Value, observe: impl FnOnce() -> Result<Value>) -> Option<Value> {
    let id = request.get("id").cloned();
    let method = request["method"].as_str();
    if request["jsonrpc"] != "2.0" || method.is_none() {
        return Some(error(id.unwrap_or(Value::Null), -32600, "Invalid Request"));
    }
    let id = id?;
    let result = match method? {
        "initialize" => json!({
            "protocolVersion":VERSION,"capabilities":{"tools":{}},
            "serverInfo":{"name":"openskydive","version":env!("CARGO_PKG_VERSION")}
        }),
        "ping" => json!({}),
        "tools/list" => json!({"tools":[{
            "name":"openskydive_observe",
            "description":"Read accessibility geometry and labels from the window selected at server startup. Does not include screenshot pixels or edit values.",
            "inputSchema":{"type":"object","additionalProperties":false},
            "annotations":{"readOnlyHint":true,"openWorldHint":false}
        }]}),
        "tools/call" if request["params"]["name"] == "openskydive_observe" => {
            let args = request["params"].get("arguments");
            if !args.is_none_or(|value| value.as_object().is_some_and(|object| object.is_empty())) {
                return Some(error(id, -32602, "The observation tool takes no arguments"));
            }
            match observe() {
                Ok(evidence) => json!({"content":[{"type":"text","text":evidence.to_string()}]}),
                Err(_) => {
                    json!({"content":[{"type":"text","text":"Cannot inspect the selected window."}],"isError":true})
                }
            }
        }
        "tools/call" => return Some(error(id, -32602, "Unknown tool")),
        _ => return Some(error(id, -32601, "Method not found")),
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stdio_mcp_lists_only_a_read_only_fixed_window_tool() {
        let requests = [
            json!({"jsonrpc":"2.0","id":1,"method":"initialize"}),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"openskydive_observe","arguments":{"window":"other"}}}),
            json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"openskydive_observe"}}),
            json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"openskydive_act"}}),
        ].map(|request| request.to_string()).join("\n");
        let mut output = Vec::new();
        let mut observed = 0;
        serve_stdio(requests.as_bytes(), &mut output, |request| {
            handle(request, || {
                observed += 1;
                Ok(json!({"window":"fixed"}))
            })
        })
        .unwrap();
        let rows: Vec<Value> = output
            .lines()
            .map(|line| serde_json::from_str(&line.unwrap()).unwrap())
            .collect();
        assert_eq!(observed, 1);
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[0]["result"]["protocolVersion"], VERSION);
        assert_eq!(rows[1]["result"]["tools"].as_array().unwrap().len(), 1);
        assert_eq!(rows[2]["error"]["code"], -32602);
        assert_eq!(
            rows[3]["result"]["content"][0]["text"],
            r#"{"window":"fixed"}"#
        );
        assert_eq!(rows[4]["error"]["code"], -32602);
    }
}
