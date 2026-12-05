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
    " - (c)  https://affolter-engineering.ch\n"
);

const INTROSPECTION_QUERY: &str = r#"query IntrospectionQuery {
  __schema {
    queryType { name }
    mutationType { name }
    subscriptionType { name }
    types {
      kind
      name
      description
      fields(includeDeprecated: true) {
        name
        description
        args {
          name
          type { ...TypeRef }
          defaultValue
        }
        type { ...TypeRef }
        isDeprecated
        deprecationReason
      }
      inputFields {
        name
        type { ...TypeRef }
        defaultValue
      }
      enumValues(includeDeprecated: true) {
        name
        isDeprecated
      }
      possibleTypes { name }
    }
  }
}
fragment TypeRef on __Type {
  kind name
  ofType { kind name ofType { kind name ofType { kind name } } }
}"#;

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
}

#[derive(Debug, Serialize)]
struct GqlRequest {
    query: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    variables: Option<Value>,
    #[serde(rename = "operationName", skip_serializing_if = "Option::is_none")]
    operation_name: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
struct GqlError {
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    locations: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    extensions: Option<Value>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
struct GqlResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    errors: Option<Vec<GqlError>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    extensions: Option<Value>,
}

#[derive(Debug, Serialize, Clone)]
struct QueryResult {
    endpoint: String,
    status: u16,
    time_ms: u128,
    response: Option<GqlResponse>,
    error: Option<String>,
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

/// Quickly colorizes a JSON value for pretty printing with indentation and syntax highlighting.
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

/// Returns a string representation of a GraphQL type reference, handling nested types like NON_NULL and LIST.
fn type_ref_str(t: &Value) -> String {
    let kind = t.get("kind").and_then(|k| k.as_str()).unwrap_or("");
    let name = t.get("name").and_then(|n| n.as_str()).unwrap_or("");
    let of_type = t.get("ofType");
    match kind {
        "NON_NULL" => format!("{}!", of_type.map(type_ref_str).unwrap_or_default()),
        "LIST" => format!("[{}]", of_type.map(type_ref_str).unwrap_or_default()),
        _ => name.to_string(),
    }
}

/// Prints a list of GraphQL errors with their messages, locations and paths.
fn print_errors(errors: &[GqlError]) {
    println!();
    println!("  {}", "Errors:".red().bold());
    for e in errors {
        println!("  {} {}", "->".red(), e.message.red());
        if let Some(ref locs) = e.locations
            && let Some(arr) = locs.as_array()
        {
            for loc in arr {
                let line = loc.get("line").and_then(|l| l.as_u64()).unwrap_or(0);
                let col = loc.get("column").and_then(|c| c.as_u64()).unwrap_or(0);
                println!("    {} line {}, column {}", "at".dimmed(), line, col);
            }
        }
        if let Some(ref path) = e.path {
            println!("    {} {}", "path:".dimmed(), path);
        }
    }
}

/// Prints a group of GraphQL types of a specific kind (OBJECT, INPUT_OBJECT, SCALAR, etc.) with their names and descriptions.
fn print_type_group(user_types: &[&Value], kind: &str, label: &str) {
    let group: Vec<&Value> = user_types
        .iter()
        .copied()
        .filter(|t| t.get("kind").and_then(|k| k.as_str()) == Some(kind))
        .collect();

    if group.is_empty() {
        return;
    }

    println!();
    println!("{} ({})", label.bold(), group.len().to_string().dimmed());

    for t in group {
        let name = t.get("name").and_then(|n| n.as_str()).unwrap_or("");
        let desc = t
            .get("description")
            .and_then(|d| d.as_str())
            .filter(|d| !d.is_empty());

        let name_colored = match kind {
            "OBJECT" => name.green().bold().to_string(),
            "INPUT_OBJECT" => name.yellow().bold().to_string(),
            "SCALAR" => name.cyan().bold().to_string(),
            "ENUM" => name.magenta().bold().to_string(),
            "INTERFACE" => name.blue().bold().to_string(),
            "UNION" => name.white().bold().to_string(),
            _ => name.normal().to_string(),
        };

        print!("  {}", name_colored);
        if let Some(d) = desc {
            let short = if d.len() > 70 { &d[..70] } else { d };
            print!("  {}", short.dimmed());
        }
        println!();

        match kind {
            "OBJECT" | "INTERFACE" => {
                if let Some(fields) = t.get("fields").and_then(|f| f.as_array()) {
                    for field in fields {
                        let fname = field.get("name").and_then(|n| n.as_str()).unwrap_or("");
                        let ftype = field.get("type").map(type_ref_str).unwrap_or_default();
                        let deprecated = field
                            .get("isDeprecated")
                            .and_then(|d| d.as_bool())
                            .unwrap_or(false);

                        if deprecated {
                            println!(
                                "    {} {}: {} {}",
                                "·".dimmed(),
                                fname.strikethrough().dimmed(),
                                ftype.as_str().cyan().dimmed(),
                                "(deprecated)".yellow().dimmed()
                            );
                        } else {
                            let args = field.get("args").and_then(|a| a.as_array());
                            let has_args = args.map(|a| !a.is_empty()).unwrap_or(false);
                            if has_args {
                                let arg_strs: Vec<String> = args
                                    .unwrap()
                                    .iter()
                                    .map(|a| {
                                        let aname =
                                            a.get("name").and_then(|n| n.as_str()).unwrap_or("");
                                        let atype =
                                            a.get("type").map(type_ref_str).unwrap_or_default();
                                        format!("{}: {}", aname, atype)
                                    })
                                    .collect();
                                println!(
                                    "    {} {}({}): {}",
                                    "·".dimmed(),
                                    fname.white(),
                                    arg_strs.join(", ").dimmed(),
                                    ftype.as_str().cyan()
                                );
                            } else {
                                println!(
                                    "    {} {}: {}",
                                    "·".dimmed(),
                                    fname.white(),
                                    ftype.as_str().cyan()
                                );
                            }
                        }
                    }
                }
            }
            "ENUM" => {
                if let Some(values) = t.get("enumValues").and_then(|v| v.as_array()) {
                    for val in values {
                        let vname = val.get("name").and_then(|n| n.as_str()).unwrap_or("");
                        let deprecated = val
                            .get("isDeprecated")
                            .and_then(|d| d.as_bool())
                            .unwrap_or(false);
                        if deprecated {
                            println!("    {} {}", "·".dimmed(), vname.strikethrough().dimmed());
                        } else {
                            println!("    {} {}", "·".dimmed(), vname.magenta());
                        }
                    }
                }
            }
            "INPUT_OBJECT" => {
                if let Some(fields) = t.get("inputFields").and_then(|f| f.as_array()) {
                    for field in fields {
                        let fname = field.get("name").and_then(|n| n.as_str()).unwrap_or("");
                        let ftype = field.get("type").map(type_ref_str).unwrap_or_default();
                        let default = field.get("defaultValue").and_then(|d| d.as_str());
                        if let Some(def) = default {
                            println!(
                                "    {} {}: {} = {}",
                                "·".dimmed(),
                                fname.white(),
                                ftype.as_str().cyan(),
                                def.yellow()
                            );
                        } else {
                            println!(
                                "    {} {}: {}",
                                "·".dimmed(),
                                fname.white(),
                                ftype.as_str().cyan()
                            );
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

/// Prints the GraphQL schema from the introspection query result, including root types and user-defined types.
fn print_schema(result: &QueryResult) {
    if let Some(ref e) = result.error {
        println!("  {}: {}", "error".red().bold(), e);
        return;
    }

    let resp = match &result.response {
        Some(r) => r,
        None => {
            println!("  {}", "no response received".red());
            return;
        }
    };

    if let Some(ref errors) = resp.errors {
        print_errors(errors);
        return;
    }

    let schema = match resp.data.as_ref().and_then(|d| d.get("__schema")) {
        Some(s) => s,
        None => {
            println!("  {}", "introspection data not found in response".red());
            return;
        }
    };

    println!();
    println!("{}", "Schema".bold().underline());
    println!();

    let root = |field: &str| {
        schema
            .get(field)
            .and_then(|t| t.get("name"))
            .and_then(|n| n.as_str())
    };
    if let Some(name) = root("queryType") {
        println!("{:22} {}", "Query type:", name.green().bold());
    }
    if let Some(name) = root("mutationType") {
        println!("{:22} {}", "Mutation type:", name.yellow().bold());
    }
    if let Some(name) = root("subscriptionType") {
        println!("{:22} {}", "Subscription type:", name.cyan().bold());
    }

    let types = match schema.get("types").and_then(|t| t.as_array()) {
        Some(t) => t,
        None => return,
    };

    let user_types: Vec<&Value> = types
        .iter()
        .filter(|t| {
            t.get("name")
                .and_then(|n| n.as_str())
                .map(|n| !n.starts_with("__"))
                .unwrap_or(false)
        })
        .collect();

    print_type_group(&user_types, "OBJECT", "Objects");
    print_type_group(&user_types, "INTERFACE", "Interfaces");
    print_type_group(&user_types, "UNION", "Unions");
    print_type_group(&user_types, "INPUT_OBJECT", "Input Types");
    print_type_group(&user_types, "ENUM", "Enums");
    print_type_group(&user_types, "SCALAR", "Scalars");

    println!();
}

/// Prints the result of a GraphQL query, optionally showing only the data section if `data_only` is true.
fn print_query_result(result: &QueryResult, data_only: bool) {
    println!();

    if let Some(ref e) = result.error {
        println!("  {}: {}", "error".red().bold(), e);
        return;
    }

    if let Some(ref resp) = result.response {
        if let Some(ref errors) = resp.errors {
            print_errors(errors);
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

/// Saves the GraphQL query result as a JSON file at the specified path.
fn save_json(result: &QueryResult, path: &str) -> Result<()> {
    let json = serde_json::to_string_pretty(result)?;
    fs::write(path, json).with_context(|| format!("failed to write JSON to {path}"))
}

/// Saves the GraphQL query result as a human-readable text file at the specified path.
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

/// Entry point of the application, parses command-line arguments, sets up the HTTP client and executes the GraphQL query or introspection request.
#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();

    if !args.quiet {
        print!("{}", BANNER);
    }

    if args.query.is_none() && args.file.is_none() && !args.introspect {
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

    // Resolve the query string
    let query_str = if args.introspect {
        INTROSPECTION_QUERY.to_string()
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
        print_schema(&result);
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

/// Unit tests for various utility functions and features of the GraphQL tool.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn type_ref_scalar() {
        let v = serde_json::json!({ "kind": "SCALAR", "name": "String", "ofType": null });
        assert_eq!(type_ref_str(&v), "String");
    }

    #[test]
    fn type_ref_non_null() {
        let v = serde_json::json!({
            "kind": "NON_NULL",
            "name": null,
            "ofType": { "kind": "SCALAR", "name": "String", "ofType": null }
        });
        assert_eq!(type_ref_str(&v), "String!");
    }

    #[test]
    fn type_ref_list() {
        let v = serde_json::json!({
            "kind": "LIST",
            "name": null,
            "ofType": { "kind": "SCALAR", "name": "Int", "ofType": null }
        });
        assert_eq!(type_ref_str(&v), "[Int]");
    }

    #[test]
    fn type_ref_non_null_list_non_null() {
        let v = serde_json::json!({
            "kind": "NON_NULL",
            "name": null,
            "ofType": {
                "kind": "LIST",
                "name": null,
                "ofType": {
                    "kind": "NON_NULL",
                    "name": null,
                    "ofType": { "kind": "OBJECT", "name": "User", "ofType": null }
                }
            }
        });
        assert_eq!(type_ref_str(&v), "[User!]!");
    }

    #[test]
    fn introspection_query_contains_schema() {
        assert!(INTROSPECTION_QUERY.contains("__schema"));
        assert!(INTROSPECTION_QUERY.contains("TypeRef"));
    }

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
