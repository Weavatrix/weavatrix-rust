# Operation reference

The default full build of `weavatrix-rust` exposes 66 analysis
operations. Rust consumers use `operations::catalog` and
`operations::call`; the standalone CLI exposes `list-tools` and `tool`.
`tools` remains a backward-compatible Rust re-export.

JSON is the stable machine-facing output. The operation catalog and generated
schemas are authoritative.

## Graph and orientation

- `graph_stats`: revision, freshness, and graph counts; the root, Git HEAD
  and graph age are on `repository_context`. The build's capability matrix
  is static, so it is returned only with `include_capabilities`; `run_audit`
  takes the same argument. Every walk
  (graph, refresh, `search_code`, clones, revision blobs) shares one
  directory policy: `.git`, `.hg`, `.svn`, `.venv`, `__pycache__`,
  `node_modules`, `target`, `vendor`, `.worktrees` and `.claude/worktrees`
  are skipped at any depth, `build`, `dist` and `coverage` only directly
  under the repository root. A nested `build/` is source; one the repository
  ignores stays out through its own ignore files. At a work tree root the walk
  also honours `.git/info/exclude` and the global `core.excludesFile` as Git
  does. `scan_exclusions.directories` names, at most 20, skipped directories
  that hold files the graph would read and that the repository's own ignore
  files do not exclude (`path`, `reason`, `candidate_files`); reason
  `git_info_exclude` or `git_global_excludes` marks one only those files
  remove. `non_product_node_kinds` counts test, fixture, data and cfg(test)
  module nodes.
  `module_map` and `run_audit.scope` carry the same object only when it is
  not empty.
- `get_node`, `get_neighbors`: exact nodes and typed direct relationships. The neighbor seed and each neighbor node are id, label, kind, language, and span unless `response_detail` is `full`. A compact row also carries direction, relation, and, when present, coupling and the call line. Test and classified neighbors stay out unless opted in.
- `query_graph`: exact seeds stay exact; a `question` is ranked against
  names, paths, and kinds. The walk is a witness subgraph: every returned
  edge has shown endpoints, and a hop the node cap cut is counted on
  `omitted.count`; `include_frontier` lists up to 200 of them by node id and
  relation. `max_nodes` (80 from exact seeds, 30 from a question) never
  counts the seeds. Each edge is source, target, kind, and, when present,
  coupling and the call line.
- `god_nodes`, `shortest_path`: connectivity review and typed paths with
  per-hop witnesses. `max_hops` (default 8) and `max_edges` (default
  1000000, at least 1) bound the search; `edges_examined` counts what it
  looked at. A search a bound ended says so in `stop_reason` (MAX_EDGES or
  MAX_HOPS) and `stop_detail` names the parameter to raise, so found false
  is then not evidence of no path. `path_kind` selects calls, dependency, or
  documentation hops. Mixed hops are not an execution chain.
- `get_community`, `list_communities`, `module_map`: deterministic
  territories. Communities default to a derived subsystem projection;
  `view=connectivity` is the older weak-component grouping. Algorithm
  parameters and explaining boundary edges are in the result.
- `build_graph`: workspace aggregators, members, targets and runner
  configurations from manifest evidence; no lockfile is read and no build tool
  is executed. `max_members` outside 1 to 2000 is an error and the applied cap
  is echoed. A registry dependency is `EXTERNAL_DECLARATION`; only a local spec
  no member claims (npm `workspace:`, `file:`, `link:`) stays unresolved and
  makes the status INCOMPLETE through `analysis.unknowns_total`. A Cargo
  `build.rs` (or `package.build`) is a `custom-build` target that
  build-dependencies name as their `source_target`.
  `internal_dependencies` follow the dependency cap with their own totals, and
  entity ids name the repository by a 64-bit digest of its root.

## Change impact and exact context

- `get_dependents`: bounded reverse blast radius. The seed and each dependent are id, label, kind, language, and span. `max_nodes` counts dependents only; `seed_count` counts the seeds, `include_seeds` lists a path seed's declarations, and `include_frontier` lists the cut hops.
- `change_impact`: Git changes mapped onto declarations when a baseline
  graph can be built. Transport `status` is `COMPLETE` when the operation
  finished; `evidence_completeness` is `INCOMPLETE` when a seed is missing,
  the walk was capped, or the requested baseline is unavailable. A missing
  file node is not proof of no dependents. File-level fallback is `coarse`.
  `token_budget` fits the top-level answer. It trims Git and documentation rows
  first, then favours changed symbols and close production dependents with
  their witnesses. Totals and omission counts describe the trimmed lists.
  A budget below the minimum reply is a caller error.
  Impacted nodes are id, label, kind, language, and span. `changed_symbols`
  lists at most `max_changed_symbols` (default 25), walked edits first;
  `changed_symbols_total` and `change_counts` count all of them, and a
  `line_shift` is listed only with `include_line_shifts`. The worktree is
  compared with the baseline the way `git diff <base>` compares it: after
  Git's clean conversion (`text`, `text=auto`, `eol`, `binary` attributes and
  `core.autocrlf` from the system, global, repository and worktree config of
  the `git` on `PATH`), with the index stat cache as the fast path, so a CRLF
  checkout of an LF blob is no change. `select_tests`, `verified_change` and
  `graph_diff` without `head_ref` use the same comparison.
- `verified_change`: impact, architecture, duplicate, API, and optional test
  evidence for plan/verify phases. `impact_depth` and `max_impact_nodes` bound
  the embedded blast radius. Selected symbols are compact nodes. Data-flow
  edges are source, target, kind, and, when present, coupling and the call line.
  The verdict reads the complete checks; by default the heavy sections are
  summarized with their totals, and `detail: "full"` or `sections` returns
  them as produced. Health blockers require a new finding from the Git
  comparison and include compact witnesses in `blocker_evidence`. Existing
  findings and incomplete comparisons request review. A compact verification
  skips edit excerpts. Use `detail: "full"` to include them or request
  `retrieval` and `dataFlow` as individual sections.
  `tests.selection` reuses the same revision diff and graphs for a short
  test plan. It shows static call evidence and any changes without a witness.
- `prepare_change`, `graph_diff`: relevant rules and structural change.
  A symbol id encodes its start line, so `graph_diff`, `change_impact`
  and `perf_attribution` pair what only one side has by file, kind and the
  id without its position before calling it removed or added. Identical
  content and start column is a line shift (`relocations.nodes_line_shifted`,
  `line_shifted_symbols`, `change: line_shift`), anything else is a
  modification, and the one declaration with the same text fingerprint in
  another file or under another name is a move (`nodes.moved`,
  `moved_symbols`, `change: relocated`). An ambiguous group stays removed
  and added.
- `select_tests`: the suites a change most plausibly needs to run - changed
  suites, a changed file's own tests, runner naming conventions in reverse,
  suites reached through bounded reverse dependencies, and suites that name a
  dispatch key whose handler reaches the change. A suite that reaches the
  change only through a dispatch hub (a function routing string keys through
  6 or more match or switch arms) without naming such a key is listed apart,
  in `weak_tests`.
  Bun `.e2e` and `.itest` suites, Swift test files, and conventional C/C++
  suite names are recognized. Parent-module mentions can corroborate
  stronger evidence and introduce a suite only when stronger evidence
  for that changed file is unavailable. `limits` includes `max_tests`
  when the answer cuts either suite list.
  Use `detail: "plan"` for changed suites and callers of changed declarations.
  The plan defaults to five tests and shows changes without a static witness.
  Rust and JavaScript/TypeScript dispatch on a string parameter can follow
  positional forwarding and prove the matching key at a specific call site.
  An indexed string option with a literal default can be proved from the
  argument's object fields. `dispatch` gives each key's source location.
  Unresolved keys are reported in `limits`.
  `http_witnesses` follows supported JavaScript and TypeScript `fetch` wrappers.
  It shows the client call sites, method, registered route, handler and
  changed declarations reached from that handler. A computed parameter is
  marked `parameterized`. The chain uses the same revision as its change.
  Supported origins are explicit loopback URLs or a loopback server imported
  by the test harness.
  The default `detail: "candidates"` keeps the wider file-based candidates.
- `search_code`, `read_source`: bounded search and verified excerpts; both
  accept `token_budget`, as do `context_bundle`, `query_graph`, `trace_endpoint`,
  `architecture_inventory`, and the available Git read operations. `search_code`
  keeps a resident content index for the process. The first search builds it
  and reports `backend: liveindex`; later searches read that index. A `glob`
  still walks the filesystem. A budgeted `search_code` response clips long
  lines around the first match and marks those excerpts `text_truncated: true`;
  use `read_source` for the full line.
  Operations that cannot apply a requested budget report
  `token_budget.applied: false` with the estimated cost.
- `inspect_symbol`, `context_bundle`: exact declarations and compact task
  worksets. `context_bundle` prioritizes the requested relationship category
  and keeps a short source preview for each related symbol. A preview that
  cuts off a definition includes `next_line` for `read_source`. Its subject is id, label,
  kind, language, and span, and its relationship rows match compact
  `get_neighbors`. `inspect_symbol` accepts a
  `label` or a `(path, line, column)` occurrence; a usage position wins over
  a same-named declaration.
- `go_to_definition`: `(path, line, column)` → resolved symbol → definition.
  It uses the occurrence already recorded on the graph, then an on-disk SCIP
  index (`index.scip` or `.scip/index.scip`) when one is already present. It
  never spawns `scip-*`, never takes github/stack-graphs as a live
  dependency, and never guesses a unique repository name. Unresolved stays
  `UNRESOLVED` and omits `definition`.
- `find_references`: occurrences of that same subject, from the graph and
  from the SCIP file when it is already on disk. Test and classified rows stay out unless `include_tests` or `include_classified` is set. The definition row stays.
- `map_stacktrace`: V8/Node, JVM, CPython and Rust panic frames from supplied
  text mapped onto repository files and the nearest graph symbol; runtime and
  dependency frames are classified from their own text.

## Health and quality

- `find_duplicates`: Type-1/2/3 clone evidence with boilerplate controls. A file named `.gen.` or `.generated.`, and a file whose header says it was generated by openapi-generator.tech, stays out unless `include_boilerplate` is set. Each
  site reports only the lines the match covers completely, plus the matching
  `start_byte`/`end_byte`, so a reported range can be compared directly.
  `strict_equal` means token-identical: indentation and comments may still
  differ between two sites. `include_strings` adds a second pass over
  multi-line string payloads - inline SQL, templates, embedded scripts - which
  the code pass sees as one token and therefore never compares.
  Files named `.gen.` or `.generated.` stay out unless `include_boilerplate` is set.
- `find_dead_code`: review candidates with entry-point, test, configuration,
  dynamic, and external-use classification. Each candidate is id, label, kind, language, and span. A type-only import does not keep its target live;
  a file compiled in by `include_str!`, `include_bytes!` or `include!` does.
  A Rust, JavaScript or TypeScript function in a reachable file that nothing
  calls, references or imports is a candidate too: 85 when private, 25 when
  exported; tests, `main` and the exports of an entry file are skipped. Candidates are sorted strongest first
  before `top_n` cuts them, and `entry_points` is a sample of at most 10 beside
  `entry_point_count`, scoped to `path` when one is set.
- `run_audit`: dependency, runtime, graph, and capability health. A named category collects only that section. At least 200 parsed edges with resolved edges under one fifth of that is REVIEW.
- `coverage_map`: ingest LCOV, Istanbul, Tarpaulin JSON, or LLVM coverage
  onto graph nodes. The engine does not run tests. Weavatrix Quality writes
  `.weavatrix/coverage/lcov.info` onto the search path. Absence is
  `measured_coverage.present = false` plus labeled static reachability,
  never a 0% or 100% claim.
- `hot_path_review`: high-connectivity/change paths for review.

These operations do not auto-delete code or turn a missing artifact into a
clean result.

## Measurement attribution

- `perf_attribution`: correlate a caller-supplied measurement series with the
  declarations that changed between the revisions that produced it.

The engine measures nothing. A harness supplies `measurements_file` - a
repository-relative tab- or comma-separated table - and the `metric` column to
read; comment rows starting with `#`, blank metric cells and revisions this
repository does not contain are reported as skipped rather than dropped. Each
adjacent pair of measurements is one step: the report states its delta, its
relative change, a verdict under the caller's `direction` and
`min_delta_percent` noise band, and the declarations whose own source extent
differs between the two revisions. Only the files whose Git blob IDs differ
are read, and each distinct revision is analyzed once.

A step whose two revisions are identical measures the harness rather than the
code, so those steps are collected into a `noise_floor` block instead of being
attributed to anything. `by_symbol` credits each declaration with the step
delta divided by the number of declarations that changed with it, and reports
the best isolation it ever had. This is co-occurrence between an external
measurement and static structural change: a step that moved forty declarations
is weak evidence for each of them, and profiler attribution it is not.

## APIs and architecture

- `list_endpoints`, `trace_endpoint`: compact HTTP inventory (a page of `max_results`, default 100, with `endpoints_total` and a `next_cursor`) and handler call paths (compact rows unless `response_detail` is `full`; a capped walk is `INCOMPLETE`). `trace_endpoint` walks from the handler the registration names (the last name passed, the decorated or attributed function, or the calls inside an inline function), ranks rows by call distance from it, reports middleware separately, and flags a route written only by test code as `test_sourced`. An App Router `route.*` file under `app` contributes one endpoint per exported HTTP method. The URL is the directory path; route groups are omitted. Private folders, parallel slots, and intercepting segments are not turned into a guessed URL. A Go struct that embeds `Unimplemented*Server` contributes `GRPC Service/Method`. A file whose first statement is `"use server"` contributes `ACTION /path/name` for each exported function. Page, layout, and route modules stay on their own rules. Generated `protoc-gen-go` files (`.pb.go`) are not indexed as symbols.
- `trace_api_contract`: cross-repository HTTP, GraphQL, gRPC, Kafka,
  RabbitMQ/AMQP, JMS, NATS, SQS, and SNS evidence. HTTP endpoints are
  routes a visible backend source exposes. A client URL matches a route
  segment by segment from a literal, a `${...}` template, or a `+`
  concatenation (`EXACT_LITERAL`, `TEMPLATE_PREFIX` for a computed base URL,
  `TEMPLATE_PARAM` for any segment, literal or computed, in a parameter
  slot). Like a router, a call binds to the most specific route that accepts
  its method (`/api/users/me` before `/api/users/:id`), and it is a method
  mismatch only when no served endpoint of a matching route accepts the
  method. Both are decided against every served endpoint: filters and bounds
  only choose the rows shown. `method` and `path` compare exactly;
  `changed_files` selects through exposing and bound handler files and
  reports files that are not in the graph. A bound that drops rows
  (`max_endpoints`, `max_matches`, `max_source_files`, a `per_item_limit`
  that cuts callsites) makes the answer `INCOMPLETE` with a reason, and a
  cut event scan blocks the event release gate. `page_size` and `cursor`
  page every contract array and `unmatched_endpoint_rows` (method, path,
  and declaring file and line of each endpoint no client reaches; the
  `unmatched_endpoints` count covers them all). Unknown arguments and wrong
  types are errors. Event
  rows whose transport is inferred only from a file-level import are
  `inferred_transport_evidence` and do not block the release gate.
- `architecture_inventory`: bounded observed architecture summary and
  independent style hypotheses by default, with complete edge and
  cycle-candidate totals; `detail: "full"` returns paged typed evidence, 50
  rows per list by default with each list's total, and an `edge_cursor` page
  does not repeat the sections the first page carried.
  Hypotheses report observed signals, contradictions, unknowns, and status;
  they do not reuse the target contract's declared style.
  `detection.architecture.name` is the ranked style and `detection.patterns`
  names each design pattern whose rule-table cues hit, including a structure
  cue when the title is different. `detection.gaps` names an unfinished
  pattern and a proved pattern that should replace a weaker one.
  The summary and a compact page carry the same bounded hypotheses overview:
  `architecture_hypotheses.evidence` is `inline` while that section fits 6000
  bytes and `digest` past it. A digest keeps every hypothesis and pattern as
  name and status, every gap as kind and pattern, and health as status,
  basis, style, and smell names. `detection.rule_reference` counts the rule
  table by proof. `response_detail: "full"` returns the unabridged section on
  the first page: observed signals, evidence, smell paths, the notes,
  `pattern_catalog`, `style_rank`, and `detection.closure`, which says whether
  each pattern is proved from structure, only hinted, or only titled.
  A cross-directory port or an inward directory
  chain can name that style when the folder title is wrong, and mvc, mvp,
  mvvm, cqrs, event_sourcing, event_bus, pub_sub, or plugin can name it when
  no ranked style cleared.
  `detection.health` summarizes the style, proved patterns, named patterns,
  and open gaps. Uncontrolled code is counted there and does not by itself
  raise health. Style smells stay on `health.smells`. `architecture.idiom`
  names a language layout when that language and its folders are present, and
  it names the style only after ranked styles miss. `repositories`, one to
  eight, adds `detection.services` with nodes, package links, a topology,
  gaps, and weak spots. The table is
  `weavatrix.architecture-rules.v1`.
- `get_architecture_contract`, `verify_architecture`: local target policy.
  The contract answer also carries `observed` facts.
- `explain_architecture_violation`, `propose_architecture_exception`: bounded
  explanations and reviewable proposals without policy writes.

## Local CI evidence

- `ci_restrictions`: parse local GitHub Actions workflows into jobs, steps,
  `needs`, static matrix declarations, artifact references, and literal check
  invocations. It follows local composite actions and supported literal helper
  and npm scripts without executing them; every `&&`/`;` command of a line and
  every `npm run` script a step names is recognised. `cargo doc` is a
  restriction whose detail says whether `RUSTDOCFLAGS` (workflow, job or step
  `env:`, or an inline `RUSTDOCFLAGS=... cargo doc` prefix) denies warnings;
  `cargo package` and `cargo publish --dry-run` are packaging restrictions,
  and a real `cargo publish` is not a check. Every run step lands in
  `restrictions` or `unresolved`; a command that is not a recognised check is
  listed as unresolved rather than dropped. `continue_on_error` is `FALSE`
  when absent (GitHub's default), `TRUE` only for a literal `true`, and
  `EXPRESSION` for a run-time value. Pass `scenario.event` (a GitHub Actions
  event name, any case), `branch` (the base branch for a pull request;
  `refs/heads/` is dropped, and `refs/tags/NAME` is read as a tag), `tag` (a
  pushed tag, event `push` only, never together with `branch`), and
  `changed_files` (repository-relative; `\` and a leading `./` are
  normalised, an absolute or `..` path is an error) for bounded trigger
  applicability. Push filters follow GitHub: one listing only tags never runs
  for a branch push, one listing only branches never runs for a tag push,
  either list can match when both are set, and path filters are not evaluated
  for a tag push. `*`, `**` and `!` patterns are matched; `?`, `+` and `[]`
  leave the trigger `UNDETERMINED`. A nested script check never applies where
  its invoking step does not. Dynamic `${{ }}` run commands, shell control
  flow, remote action bodies, execution, and remote merge enforcement remain
  explicit unknowns listed in `unresolved`. `scope` is a substring of the
  workflow path; one that matches nothing is status `NOT_FOUND` with
  `scope_available`. `config_inputs.read` lists only the files the answer
  cites (its workflows and restriction sources) with `read_total`;
  `inventory_total` counts every config input, all covered by
  `analysis_identity.source_manifest_digest`. `target_kinds` is omitted when
  empty. `token_budget` trims config digests, workflows, and unresolved before
  restrictions, and each cut list's `_truncated` flag says so.
- `explain_restriction`: retrieve one finding by its stable `id`, including
  source digest, byte span when available, applicability, and failure effect.
  A configured coverage threshold is not measured coverage. A local workflow
  is not a required status check.

- `ci_protection`: candidate checks and declared rule bindings for an
  explicit `files` list. Component and membership ids in the answer are path
  labels, and `restrictions_unresolved` is capped at 20. A worktree file the
  graph does not hold is `in_graph: false` and `UNMATCHED`, binds to no
  member, and makes the answer INCOMPLETE. A
  `cargo test` candidate selects the targets its flags build (`--all-targets`
  adds benches; plain `cargo test` covers lib, bin, test, and example
  targets). It does not read the
  worktree diff and is not attached to `prepare_change`, `change_impact`,
  `verified_change`, or `graph_diff`. Execution and provider enforcement stay
  unproven.

## Git and repositories

- `git_history`: bounded history/churn/co-change without spawning Git.
- `git_fetch`: shallow-clone one URL at one ref into a cache and return
  `checkout`. Depth is 1. This launches git and writes only the cache. The
  process root stays pinned.
- `cross_repo_git`: histories, shared commits, or diffs across local roots.
- `open_repo`, `list_known_repos`, `rebuild_graph`: process-local state.

## Native Rust extensions

- `semantic_link`: rank a text query with `weavatrix-token-hash-v1` (name, path, nearby doc comment, declaration line, and a short body; test paths rank lower), or link a non-empty caller-supplied vectors array. That hash is not a neural embedding.

Nearest-neighbor search, SEO page links, and the event journal stay in
`weavatrix-search-vector`, `weavatrix-semantic`, and `weavatrix-memory`.
They are not MCP tools. The engine does not call an embedding service.

## n8n workflows

- `n8n_inventory`: exported workflows, nodes, completeness, and coverage.
- `n8n_trace`: bounded `flows_to`, `depends_on_output`, `handles_error_with`,
  and `calls_workflow` walks with a 100-node page and cursor.
- `n8n_context`: selected node or workflow dependencies, expressions,
  consumers (including Execute Workflow callers in other workflows), and
  explicit runtime gaps. `fragments` holds the node's own JSON object from the
  export, found by its enclosing braces (n8n writes `parameters` before
  `id`, `name` and `type`), with its real `start_line`/`end_line`; a Code
  node adds its program decoded line by line, and a workflow shows its
  top-level keys with nodes and connections collapsed. A string over 160
  characters is shortened inside its quotes (`shortened`), a tall object keeps its first 30
  and last 10 lines, and secret values are `[redacted]`.

n8n is recognized after JSON parse. Same display names in different workflow
files stay distinct. Missing subworkflows are reported as not provided.
Secrets, cookies, auth headers, URL credentials, `pinData`, `staticData`, and
`$env` values are not placed on the default graph or context. This is not a
live n8n API, editor, or executor.

## Dify apps

- `dify_inventory`: exported apps, nodes, mode, DSL version, and coverage.
- `dify_trace`: bounded `flows_to`, `depends_on_output`, selector, and
  typed data-relation walks with a 100-node page and cursor.
- `dify_context`: selected node or app dependencies, selector/marker sites,
  downstream consumers (`flows_to` successors and readers of its output or
  of a variable it writes), its own YAML lines, and explicit runtime gaps.
  Every section is always computed; `max_related` caps each one, and
  `bounds.sections` reports found, shown, and truncated per section. Labels
  resolve only to Dify apps, nodes (title or raw export id), and app
  variables.

Dify is recognized after YAML parse. Same display names in different app
files stay distinct. Chat and other modes are recognized without a fake
empty successful graph. Secrets, env values, and credential-shaped labels
are not placed on the default graph or context. This is not a live Dify
API, editor, or executor.

## Agent packages

- `agent_inventory`: Agent Plugins, Skills, and MCP server bindings from
  local `plugin.json`, `mcp.json`, and `SKILL.md` files.
- `agent_trace`: declared profile, package path, transport, and bindings
  for one plugin, skill, or server.
- `agent_context`: source fragments plus explicit gaps. Commands are not
  executed. `allowed-tools` stays a declaration, not a grant.
- `agent_change_impact`: compare two catalog snapshots on a supported
  schema subset. Unsupported keywords stay undetermined. A boolean
  `enum: [true, false]` is not a restriction. `integer` to `number` is a
  widening. Duplicate tool labels are `ambiguous-identity`. Skill hits
  are declared `allowed-tools`, not proven calls. Incomplete pagination
  does not become a deletion.

Same display names in different packages stay distinct. Unknown extension
namespaces remain visible. Native Cursor/Claude overlays are recorded as
client profiles, not as Agent Plugins 1.0.0. This is not a plugin
runtime, gateway, or policy authority.

## Web3 ABIs

- `web3_inventory`: supplied ABI JSON, solc/Foundry artifacts, and static
  viem/wagmi consumers.
- `web3_trace`: walks breadth-first from the seed over proved bindings,
  calls, imports, and a call site's enclosing function, to `depth` (default 8,
  at most 32). A step's `hop` is its fewest edges from the seed, steps come
  nearest first, and a file, repository, or package node never links two call
  sites. `call_sites` gives each call site its own row with `file:line`
  and its binding; an artifact is cited only when it exists in the
  repository, otherwise `artifact_not_found` or `unresolved`. A cut
  reports truncation instead of pretending the walk finished.
- `web3_impact`: requires baseline and candidate artifact paths. A missing
  candidate is `missing_input`, not `MEMBER_REMOVED`. Consumers stay on
  the paired artifact files. Layout risk is a boolean, not an educational
  decoder witness.
- `web3_context`: member fragments, consumers, and deployment gaps.

Artifact decode is not a source/build proof. Comments and string examples
are not consumers. Property text inside a comment is not the callee.

## Mermaid diagrams

- `diagram_inventory`: flowchart regions in `.mmd`, `.mermaid`, and
  Markdown/MDX fences, plus explicit `.weavatrix/diagram-links.json`
  bindings.
- `diagram_trace`: walks `declared_architecture` arrows only.
- `diagram_context`: source fragments, exact bindings, and gaps.

Drawn arrows are never production `calls`. Matching the word Auth is not
an exact binding. Sequence, draw.io, and Excalidraw are not in this
release.

## Common result rules

Repository-state operations execute against an identified root and revision;
results that cross repositories or revisions label those boundaries
explicitly. Every answer carries `repository_context` with the root printed
one way (no `\\?\` prefix, `/` separators) and `head`, the first 12 hex
digits of Git HEAD. `graph_stats`, `list_known_repos`, `open_repo`,
`rebuild_graph`, and any call with `response_detail` full carry the full block:
`root`, `git_head`, `graph_age_seconds`, and `scan_revision`, minus a revision
the answer already prints. `run_audit` and `trace_api_contract` always carry
`scan_revision`, the value revision-bound evidence names.
`expected_repository` accepts that root or its bare folder name. The four
envelope arguments are one line each in the schemas; `server_instructions()`
explains them once for the MCP `initialize` result. Large collections expose
`total`, `has_more`, and `next_cursor`.
Evidence records carry extractor, evidence class, confidence, and optional
source span. Ambiguous short symbol names are rejected instead of attached to
a guessed target.
