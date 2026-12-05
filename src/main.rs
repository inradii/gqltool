mod fingerprint;
mod introspect;

use std::{fs, time::Instant};

use anyhow::{Context, Result};
use clap::Parser;
use colored::Colorize;
use reqwest::{Client, Proxy, header::HeaderMap};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const BANNER: &str = concat!(
    "\nGraphQL Tool (gqltool) ",
    env!("CARGO_PKG_VERSION"),
    " - (c) inradii technologies\n"
);

#[derive(Parser, Debug)]
#[command(
    name = "gqltool",
    about = "Tool to interact with and explore GraphQL APIs",
    version,
    after_help = "Examples:\n  gqltool -e https://api.example.com/graphql -q 'query { users { id name } }'\n  gqltool -e https://api.example.com/graphql --introspect\n  gqltool -e https://api.example.com/graphql -f query.graphql -V '{\"id\":1}'\n  gqltool -e https://api.example.com/graphql -q 'query { me { id } }' -t mytoken"
)]
struct Args {
    /// GraphQL endpoint URL
    #[arg(short, long)]
    endpoint: String,

    /// GraphQL query or mutation string
    #[arg(short, long, conflicts_with = "file")]
    query: Option<String>,

    /// Read GraphQL query from a file
    #[arg(short, long, conflicts_with = "query")]
    file: Option<String>,

    /// Run introspection query to explore the schema
    #[arg(short = 'i', long, conflicts_with_all = ["query", "file"])]
    introspect: bool,

    /// JSON-encoded variables for the query, e.g., '{"id": 1}'
    #[arg(short = 'V', long)]
    variables: Option<String>,

    /// GraphQL operation name (for multi-operation documents)
    #[arg(short = 'n', long = "operation")]
    operation_name: Option<String>,

    /// Bearer token for the Authorization header
    #[arg(short, long)]
    token: Option<String>,

    /// Add a custom request header, e.g. 'X-Api-Key: secret' (repeatable)
    #[arg(short = 'H', long = "header", action = clap::ArgAction::Append)]
    headers: Option<Vec<String>>,

    /// HTTP proxy URL (e.g., http://127.0.0.1:8080)
    #[arg(long)]
    proxy: Option<String>,

    /// Accept invalid or self-signed TLS certificates
    #[arg(short = 'k', long)]
    insecure: bool,

    /// Request timeout in seconds
    #[arg(short = 'T', long, default_value = "30")]
    timeout: u64,

    /// Show only the data field (strips the response envelope)
    #[arg(short, long)]
    data_only: bool,

    /// Save full response as JSON to this file path
    #[arg(short, long)]
    json: Option<String>,

    /// Save response as plain text to this file path
    #[arg(short, long)]
    output: Option<String>,

    /// Suppress banner and informational output
    #[arg(short, long)]
    quiet: bool,

    /// Fingerprint the GraphQL server engine
    #[arg(long, conflicts_with_all = ["query", "file", "introspect"])]
    fingerprint: bool,
}

#[derive(Debug, Serialize)]
pub struct GqlRequest {
    pub query: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variables: Option<Value>,
    #[serde(rename = "operationName", skip_serializing_if = "Option::is_none")]
    pub operation_name: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct GqlError {
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locations: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extensions: Option<Value>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct GqlResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub errors: Option<Vec<GqlError>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extensions: Option<Value>,
}

#[derive(Debug, Serialize, Clone)]
pub struct QueryResult {
    pub endpoint: String,
    pub status: u16,
    pub time_ms: u128,
    pub response: Option<GqlResponse>,
    pub error: Option<String>,
}

async fn execute(
    client: &Client,
    endpoint: &str,
    query: &str,
    variables: Option<Value>,
    operation_name: Option<String>,
) -> QueryResult {
    let req = GqlRequest {
        query: query.to_string(),
        variables,
        operation_name,
    };

    let start = Instant::now();
    let result = client.post(endpoint).json(&req).send().await;
    let elapsed = start.elapsed().as_millis();

    match result {
        Ok(resp) => {
            let status = resp.status().as_u16();
            match resp.json::<GqlResponse>().await {
                Ok(gql) => QueryResult {
                    endpoint: endpoint.to_string(),
                    status,
                    time_ms: elapsed,
                    response: Some(gql),
                    error: None,
                },
                Err(e) => QueryResult {
                    endpoint: endpoint.to_string(),
                    status,
                    time_ms: elapsed,
                    response: None,
                    error: Some(format!("failed to parse response: {e}")),
                },
            }
        }
        Err(e) => QueryResult {
            endpoint: endpoint.to_string(),
            status: 0,
            time_ms: elapsed,
            response: None,
            error: Some(e.to_string()),
        },
    }
}

fn colorize_json(value: &Value, depth: usize) -> String {
    let pad = "  ".repeat(depth);
    let inner = "  ".repeat(depth + 1);
    match value {
        Value::Null => "null".red().dimmed().to_string(),
        Value::Bool(b) => b.to_string().magenta().bold().to_string(),
        Value::Number(n) => n.to_string().yellow().to_string(),
        Value::String(s) => serde_json::to_string(s)
            .unwrap_or_default()
            .green()
            .to_string(),
        Value::Array(arr) if arr.is_empty() => "[]".to_string(),
        Value::Array(arr) => {
            let items = arr
                .iter()
                .map(|v| format!("{}{}", inner, colorize_json(v, depth + 1)))
                .collect::<Vec<_>>()
                .join(",\n");
            format!("[\n{}\n{}]", items, pad)
        }
        Value::Object(obj) if obj.is_empty() => "{}".to_string(),
        Value::Object(obj) => {
            let items = obj
                .iter()
                .map(|(k, v)| {
                    let key = format!("\"{}\"", k).cyan().bold().to_string();
                    format!("{}{}: {}", inner, key, colorize_json(v, depth + 1))
                })
                .collect::<Vec<_>>()
                .join(",\n");
            format!("{{\n{}\n{}}}", items, pad)
        }
    }
}

fn print_query_result(result: &QueryResult, data_only: bool) {
    println!();

    if let Some(ref e) = result.error {
        println!("  {}: {}", "error".red().bold(), e);
        return;
    }

    if let Some(ref resp) = result.response {
        if let Some(ref errors) = resp.errors {
            introspect::print_errors(errors);
        }

        if data_only {
            if let Some(ref data) = resp.data {
                println!("{}", colorize_json(data, 0));
            }
        } else {
            let full = serde_json::to_value(resp).unwrap_or(Value::Null);
            println!("{}", colorize_json(&full, 0));
        }
    }
}

fn save_json(result: &QueryResult, path: &str) -> Result<()> {
    let json = serde_json::to_string_pretty(result)?;
    fs::write(path, json).with_context(|| format!("failed to write JSON to {path}"))
}

fn save_text(result: &QueryResult, path: &str) -> Result<()> {
    let sep = "=".repeat(60);
    let mut out = format!("gqltool - GraphQL API Tool\n{sep}\n\n");
    out.push_str(&format!("Endpoint : {}\n", result.endpoint));
    out.push_str(&format!("Status   : {}\n", result.status));
    out.push_str(&format!("Time     : {} ms\n\n", result.time_ms));
    if let Some(ref e) = result.error {
        out.push_str(&format!("Error: {e}\n"));
    } else if let Some(ref resp) = result.response {
        if let Some(ref errors) = resp.errors {
            out.push_str("GraphQL Errors:\n");
            for e in errors {
                out.push_str(&format!("  - {}\n", e.message));
            }
            out.push('\n');
        }
        let json = serde_json::to_string_pretty(&resp.data).unwrap_or_default();
        out.push_str(&format!("Data:\n{json}\n"));
    }
    fs::write(path, out).with_context(|| format!("failed to write output to {path}"))
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();

    if !args.quiet {
        print!("{}", BANNER);
    }

    if args.query.is_none() && args.file.is_none() && !args.introspect && !args.fingerprint {
        eprintln!(
            "{}: one of --query, --file, or --introspect is required",
            "error".red().bold()
        );
        std::process::exit(1);
    }

    // Build request headers
    let mut header_map = HeaderMap::new();
    header_map.insert(
        reqwest::header::USER_AGENT,
        format!("gqltool/{}", env!("CARGO_PKG_VERSION"))
            .parse()
            .unwrap(),
    );
    header_map.insert(reqwest::header::ACCEPT, "application/json".parse().unwrap());

    if let Some(ref token) = args.token {
        header_map.insert(
            reqwest::header::AUTHORIZATION,
            format!("Bearer {token}")
                .parse()
                .context("invalid token value")?,
        );
    }

    if let Some(ref hdrs) = args.headers {
        for h in hdrs {
            let (name, value) = h
                .split_once(':')
                .with_context(|| format!("invalid header '{h}': expected 'Name: Value'"))?;
            let name = name.trim();
            let value = value.trim();
            let hname: reqwest::header::HeaderName = name
                .parse()
                .with_context(|| format!("invalid header name '{name}'"))?;
            let hvalue: reqwest::header::HeaderValue = value
                .parse()
                .with_context(|| format!("invalid header value '{value}'"))?;
            header_map.insert(hname, hvalue);
        }
    }

    let mut builder = Client::builder()
        .timeout(std::time::Duration::from_secs(args.timeout))
        .danger_accept_invalid_certs(args.insecure)
        .default_headers(header_map);

    if let Some(ref proxy_url) = args.proxy {
        builder = builder.proxy(Proxy::all(proxy_url).context("invalid proxy URL")?);
    }

    let client = builder.build()?;

    if args.fingerprint {
        if !args.quiet {
            println!("\n{} {}", "fingerprint".bold(), args.endpoint.bold());
        }
        match fingerprint::probe(&client, &args.endpoint).await {
            Ok((errors, headers, status, time_ms)) => {
                if !args.quiet {
                    let status_display = match status {
                        200..=299 => status.to_string().green().bold(),
                        300..=399 => status.to_string().cyan(),
                        400..=499 => status.to_string().yellow(),
                        500..=599 => status.to_string().red().bold(),
                        _ => "ERR".to_string().red().bold(),
                    };
                    println!("Status: {}\nTime:   {} ms", status_display, time_ms);
                }
                let fp = fingerprint::detect_engine(&errors, &headers, status);
                fingerprint::print_fingerprint(&fp, &errors);
            }
            Err(e) => eprintln!("{}: {}", "error".red().bold(), e),
        }
        return Ok(());
    }

    // Resolve the query string
    let query_str = if args.introspect {
        introspect::INTROSPECTION_QUERY.to_string()
    } else if let Some(ref q) = args.query {
        q.clone()
    } else if let Some(ref f) = args.file {
        fs::read_to_string(f).with_context(|| format!("failed to read query file '{f}'"))?
    } else {
        unreachable!()
    };

    let variables: Option<Value> = if let Some(ref v) = args.variables {
        Some(serde_json::from_str(v).context("failed to parse variables as JSON")?)
    } else {
        None
    };

    if !args.quiet {
        let mode = if args.introspect {
            "introspect"
        } else {
            "query"
        };
        println!("\n{} {}", mode.bold(), args.endpoint.bold());
    }

    let result = execute(
        &client,
        &args.endpoint,
        &query_str,
        variables,
        args.operation_name.clone(),
    )
    .await;

    if !args.quiet {
        let status_display = match result.status {
            200..=299 => result.status.to_string().green().bold(),
            300..=399 => result.status.to_string().cyan(),
            400..=499 => result.status.to_string().yellow(),
            500..=599 => result.status.to_string().red().bold(),
            _ => "ERR".to_string().red().bold(),
        };
        println!("Status: {}\nTime:   {} ms", status_display, result.time_ms);
    }

    if args.introspect {
        introspect::print_schema(&result);
    } else {
        print_query_result(&result, args.data_only);
    }

    if let Some(ref path) = args.json {
        save_json(&result, path)?;
        if !args.quiet {
            println!("  JSON saved to: {path}");
        }
    }

    if let Some(ref path) = args.output {
        save_text(&result, path)?;
        if !args.quiet {
            println!("  Output saved to: {path}");
        }
    }

    let has_error = result.error.is_some()
        || result
            .response
            .as_ref()
            .and_then(|r| r.errors.as_ref())
            .map(|e| !e.is_empty())
            .unwrap_or(false);

    if has_error {
        std::process::exit(1);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colorize_null_contains_null() {
        let result = colorize_json(&Value::Null, 0);
        assert!(result.contains("null"));
    }

    #[test]
    fn colorize_number_contains_value() {
        let result = colorize_json(&serde_json::json!(42), 0);
        assert!(result.contains("42"));
    }

    #[test]
    fn colorize_bool_contains_value() {
        assert!(colorize_json(&Value::Bool(true), 0).contains("true"));
        assert!(colorize_json(&Value::Bool(false), 0).contains("false"));
    }

    #[test]
    fn colorize_string_quoted() {
        let result = colorize_json(&Value::String("hello".to_string()), 0);
        assert!(result.contains("\"hello\""));
    }

    #[test]
    fn colorize_empty_array() {
        let result = colorize_json(&serde_json::json!([]), 0);
        assert_eq!(result, "[]");
    }

    #[test]
    fn colorize_empty_object() {
        let result = colorize_json(&serde_json::json!({}), 0);
        assert_eq!(result, "{}");
    }
}
