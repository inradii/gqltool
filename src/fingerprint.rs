use std::time::Instant;

use anyhow::{Context, Result};
use colored::Colorize;
use reqwest::Client;

use crate::{GqlError, GqlRequest, GqlResponse};

const PROBE_QUERY: &str = "{ __typename thisFieldDoesNotExist }";

pub struct Fingerprint {
    pub engine: &'static str,
    pub confidence: &'static str,
}

/// Represents a detected GraphQL engine fingerprint.
pub async fn probe(
    client: &Client,
    endpoint: &str,
) -> Result<(Vec<GqlError>, Vec<(String, String)>, u16, u128)> {
    let req = GqlRequest {
        query: PROBE_QUERY.to_string(),
        variables: None,
        operation_name: None,
    };
    let start = Instant::now();
    let resp = client
        .post(endpoint)
        .json(&req)
        .send()
        .await
        .context("probe request failed")?;
    let elapsed = start.elapsed().as_millis();
    let status = resp.status().as_u16();
    let headers: Vec<(String, String)> = resp
        .headers()
        .iter()
        .filter_map(|(k, v)| v.to_str().ok().map(|v| (k.to_string(), v.to_string())))
        .collect();
    let gql: GqlResponse = resp
        .json()
        .await
        .context("probe response is not valid JSON")?;
    Ok((gql.errors.unwrap_or_default(), headers, status, elapsed))
}

/// Detect the GraphQL engine based on errors, headers and HTTP status code.
pub fn detect_engine(
    errors: &[GqlError],
    headers: &[(String, String)],
    status: u16,
) -> Fingerprint {
    // HTTP 422 is used specifically by graphql-go for validation errors
    if status == 422 {
        return Fingerprint {
            engine: "graphql-go",
            confidence: "high",
        };
    }
    // Header-based detection before error message inspection
    for (k, v) in headers {
        let kl = k.to_lowercase();
        if kl == "x-hasura-request-id" || (kl == "server" && v.to_lowercase().contains("hasura")) {
            return Fingerprint {
                engine: "Hasura",
                confidence: "high",
            };
        }
    }
    for e in errors {
        let msg = &e.message;
        if let Some(ref ext) = e.extensions {
            if let Some(code) = ext.get("code").and_then(|c| c.as_str()) {
                if code.starts_with("HC") {
                    return Fingerprint {
                        engine: "Hot Chocolate",
                        confidence: "high",
                    };
                }
                if matches!(code, "GRAPHQL_VALIDATION_FAILED" | "BAD_USER_INPUT") {
                    return Fingerprint {
                        engine: "Apollo Server",
                        confidence: "high",
                    };
                }
            }
        }
        if msg.contains("not found in type:") {
            return Fingerprint {
                engine: "Hasura",
                confidence: "high",
            };
        }
        if msg.contains("doesn't exist on type") {
            return Fingerprint {
                engine: "graphql-ruby",
                confidence: "high",
            };
        }
        if msg.contains("is not a member of") {
            return Fingerprint {
                engine: "Sangria",
                confidence: "high",
            };
        }
        if msg.contains("Unknown field ") {
            return Fingerprint {
                engine: "Juniper",
                confidence: "high",
            };
        }
        // Python graphql-core (Strawberry, Ariadne, Graphene 3+): single-quoted names
        if msg.contains("Cannot query field '") {
            return Fingerprint {
                engine: "graphql-core (Python)",
                confidence: "medium",
            };
        }
        // graphql-js and derivatives: double-quoted names
        if msg.contains("Cannot query field \"") {
            if e.extensions.as_ref().and_then(|x| x.get("code")).is_some() {
                return Fingerprint {
                    engine: "Apollo Server",
                    confidence: "medium",
                };
            }
            return Fingerprint {
                engine: "graphql-js",
                confidence: "low",
            };
        }
    }
    Fingerprint {
        engine: "unknown",
        confidence: "none",
    }
}

/// Print the detected GraphQL engine fingerprint and associated errors.
pub fn print_fingerprint(fp: &Fingerprint, errors: &[GqlError]) {
    println!();
    println!("Engine:     {}", fp.engine.cyan().bold());
    let conf = match fp.confidence {
        "high" => fp.confidence.green().bold().to_string(),
        "medium" => fp.confidence.yellow().bold().to_string(),
        _ => fp.confidence.dimmed().to_string(),
    };
    println!("Confidence: {}", conf);
    if !errors.is_empty() {
        println!("Probe response:");
        for e in errors {
            println!("  {} {}", "·".dimmed(), e.message.dimmed());
        }
    }
}
