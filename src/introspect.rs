use colored::Colorize;
use serde_json::Value;

use crate::{GqlError, QueryResult};

pub const INTROSPECTION_QUERY: &str = r#"query IntrospectionQuery {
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

pub fn print_errors(errors: &[GqlError]) {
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

pub fn print_schema(result: &QueryResult) {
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
}
