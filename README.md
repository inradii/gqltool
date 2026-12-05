# gqltool

Tool to interact with and explore GraphQL APIs. It sends queries or
mutations to a GraphQL endpoint and displays the response with colorized
JSON output, schema introspection with type browsing, server engine
fingerprinting, authentication support and optional JSON or text file
output.

## What it does

GraphQL APIs expose a rich type system through introspection and accept
queries and mutations over HTTP. `gqltool` lets you fire off queries from
the command line, inspect an API's full schema at a glance, identify the
server engine behind an endpoint, pass variables and Bearer tokens and
pipe results into files for further processing.

## Install

### Build from source

Requires a Rust toolchain and a C linker (`gcc`).

```sh
git clone <repo>
cd gqltool
cargo build --release
./target/release/gqltool --help
```

### Nix flake

```sh
nix build          # produces result/bin/gqltool
nix run . -- -e https://api.example.com/graphql --introspect
nix develop        # dev shell with cargo + gcc
```

## Testing

Run the unit tests inside the Nix dev shell (provides `gcc` required
by the `aws-lc-rs` dependency):

```sh
nix develop
cargo test
```

Or run them entirely through Nix without entering a shell:

```sh
nix flake check
```

## Usage

```sh
gqltool -e <endpoint> [OPTIONS]
```

### Options

| Flag | Default | Description |
| ---- | ------- | ----------- |
| `-e, --endpoint` | *(required)* | GraphQL endpoint URL |
| `-q, --query` | - | GraphQL query or mutation string |
| `-f, --file` | - | Read GraphQL query from a file |
| `-i, --introspect` | - | Run introspection to explore the schema |
| `-V, --variables` | - | JSON-encoded variables, e.g. `'{"id":1}'` |
| `-n, --operation` | - | Operation name (for multi-operation documents) |
| `-t, --token` | - | Bearer token for the Authorization header |
| `-H, --header` | - | Custom request header, repeatable (`"Name: Value"`) |
| `--proxy` | - | Proxy URL (`http://...` or `socks5://...`) |
| `-k, --insecure` | - | Accept invalid/self-signed TLS certificates |
| `-T, --timeout` | `30` | Request timeout in seconds |
| `-d, --data-only` | - | Show only the `data` field (strips the envelope) |
| `-o, --output` | - | Save response as plain text to a file |
| `-j, --json` | - | Save full response as JSON to a file |
| `-q, --quiet` | - | Suppress banner and status output |
| `--fingerprint` | - | Fingerprint the GraphQL server engine |

## Fingerprinting

`--fingerprint` identifies the GraphQL server engine behind an endpoint
with a single probe request. It sends one intentionally invalid query and
analyses the error message wording, `extensions.code` fields, and HTTP
response headers to determine the engine — no sequential probing.

```sh
gqltool -e https://api.example.com/graphql --fingerprint
```

Example output:

```text
fingerprint https://api.example.com/graphql
Status: 200
Time:   42 ms

Engine:     Apollo Server
Confidence: high
Probe response:
  · Cannot query field "thisFieldDoesNotExist" on type "Query".
```

### Detected engines

| Engine | Signal | Confidence |
| ------ | ------ | ---------- |
| graphql-go | HTTP 422 response status | high |
| Hasura | `x-hasura-request-id` header or `"not found in type:"` error | high |
| Hot Chocolate | `extensions.code` starts with `HC` | high |
| Apollo Server | `extensions.code` = `GRAPHQL_VALIDATION_FAILED` | high |
| graphql-ruby | Error contains `"doesn't exist on type"` | high |
| Sangria | Error contains `"is not a member of"` | high |
| Juniper | Error contains `"Unknown field "` | high |
| graphql-core (Python) | Error uses single-quoted field name | medium |
| Apollo Server | graphql-js error format & `extensions.code` present | medium |
| graphql-js | Error uses double-quoted field name | low |

Strawberry, Ariadne and Graphene 3+ all use graphql-core under the hood
and are reported as `graphql-core (Python)`.

## Examples

### countries.trevorblades.com - country data API

A free, public GraphQL API with no authentication required.
Endpoint: `https://countries.trevorblades.com/`

Explore the schema:

```sh
gqltool -e https://countries.trevorblades.com/ --introspect
```

List all countries with their capital and currency:

```sh
gqltool -e https://countries.trevorblades.com/ \
  -q 'query { countries { code name capital currency } }'
```

Look up a specific country by code using a variable:

```sh
gqltool -e https://countries.trevorblades.com/ \
  -q 'query GetCountry($code: ID!) { country(code: $code) { name capital languages { name } currencies } }' \
  -V '{"code": "DE"}'
```

Extract just the country name via `--data-only` and `jq`:

```sh
gqltool -e https://countries.trevorblades.com/ \
  -q 'query GetCountry($code: ID!) { country(code: $code) { name } }' \
  -V '{"code": "CH"}' \
  --data-only | jq -r '.country.name'
```

List all countries in a continent and save to JSON:

```sh
gqltool -e https://countries.trevorblades.com/ \
  -q 'query { continent(code: "EU") { name countries { code name capital } } }' \
  -j europe.json
```

### Generic examples

Explore a schema with introspection:

```sh
gqltool -e https://api.example.com/graphql --introspect
```

Send a query:

```sh
gqltool -e https://api.example.com/graphql -q 'query { users { id name email } }'
```

Send a query with variables:

```sh
gqltool -e https://api.example.com/graphql \
  -q 'query GetUser($id: ID!) { user(id: $id) { id name } }' \
  -V '{"id": "1"}'
```

Authenticate with a Bearer token:

```sh
gqltool -e https://api.example.com/graphql \
  -q 'query { me { id email } }' \
  -t eyJhbGciOiJIUzI1NiJ9...
```

Read query from a file and save results as JSON:

```sh
gqltool -e https://api.example.com/graphql -f query.graphql -j result.json
```

Use an API key header with a proxy, ignore TLS errors:

```sh
gqltool -e https://target.local/graphql \
  -H 'X-Api-Key: secret' \
  -k --proxy http://127.0.0.1:8080 \
  --introspect
```

Show only the data field (useful for piping into `jq`):

```sh
gqltool -e https://api.example.com/graphql \
  -q 'query { users { id name } }' \
  --data-only | jq '.users[].name'
```

Send a mutation:

```sh
gqltool -e https://api.example.com/graphql \
  -q 'mutation CreateUser($name: String!) { createUser(name: $name) { id } }' \
  -V '{"name": "Alice"}' \
  -t mytoken
```

## Output

```text
  GraphQL Tool (gqltool) 0.6.1 - (c) https://affolter-engineering.ch

  introspect https://api.example.com/graphql
  status 200 · 83ms

  Schema
  ──────────────────────────────────────────────────────────

  Query type:            Query
  Mutation type:         Mutation

  Objects (4)

    Query
      · users(): [User!]!
      · user(id: ID!): User

    User
      · id: ID!
      · name: String!
      · email: String

  Enums (1)

    Role
      · ADMIN
      · USER
      · GUEST

  Scalars (5)

    String
    Boolean
    Int
    Float
    ID
```

## License

MIT
