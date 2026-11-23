---
name: weavatrix
description: Use the native Weavatrix MCP for local repository intelligence across Rust, JavaScript, TypeScript, Python, Go, Java, C, C++, C#, SQL, GraphQL, Protobuf, infrastructure, event transports, exported n8n or Dify workflows, Agent packages, and Mermaid flowcharts. Trigger for codebase orientation, source search, dependency and call graphs, endpoint or transport tracing, cross-repository impact, dead-code and duplicate review, Health audits, architecture checks, Git history, coverage, semantic symbol ranking, n8n or Dify workflow inventory, agent catalogs, and diagram inventory or impact.
---

# Weavatrix

Use Weavatrix as the evidence layer for repository work. Start with the
smallest graph query that answers the task, inspect decisive source spans, and
then use repository-native tests or benchmarks for behavioral proof.

## Start

1. Call `graph_stats` to confirm the active repository and graph revision.
   Every answer also carries `repository_context` (root and short HEAD);
   when the conversation names a repository, pass `expected_repository` so a
   stale retarget fails loudly instead of answering about the wrong root.
2. Use `module_map` (optionally `depth`) for orientation or `search_code`
   for a known literal. `search_code` reuses a resident content index after
   the first search in the process. A `glob` still scans files.
3. Pin an exact symbol with `inspect_symbol` or `context_bundle`. When the
   evidence is a usage, call `go_to_definition` with `(path, line, column)`
   instead of a name; `find_references` lists the occurrences of that
   resolved symbol.
4. Expand only with `get_neighbors`, `get_dependents`, `query_graph`, or
   `shortest_path` when the task needs relationship evidence.

Call `rebuild_graph` only when the active repository changed before the
server's refresh completed or when deliberately changing graph mode.

## Route the task

- API inventory: `list_endpoints`; one request path: `trace_endpoint`.
- GraphQL, gRPC/Protobuf, Kafka, RabbitMQ/AMQP, NATS, SNS/SQS, or JMS across
  repositories: `list_known_repos`, then `trace_api_contract` with an explicit
  backend, clients, and transport.
- Cross-repository Git evidence: `cross_repo_git`.
- Branch or patch impact: `change_impact`; transitive symbol risk:
  `get_dependents`; structural drift: `graph_diff`.
- Repository health: `run_audit`, then targeted `find_dead_code`,
  `find_duplicates`, and `hot_path_review`. For measured coverage, run
  Weavatrix Quality `quality_run` first (or place a report on a
  `coverage_map` search path), then call `coverage_map`. `coverage_map`
  never executes tests. A missing report is unmeasured, not 0%. Read
  [references/tools/coverage_map.md](references/tools/coverage_map.md).
- Intended architecture: `get_architecture_contract`, `prepare_change`, then
  `verify_architecture`; explain or propose an exception only for a concrete
  violation fingerprint.
- Change gate: use `verified_change` with the same task and base revision in
  plan and verify phases.
- Phrase or caller-supplied embeddings over the code graph: `semantic_link`.
  Nearest-neighbor search, SEO page links, and the event journal are library
  crates, not MCP tools.
- Exported n8n workflows: `n8n_inventory`, then `n8n_trace` or `n8n_context`.
  This is static graph evidence, not a live n8n API or executor.
- Exported Dify YAML: `dify_inventory`, then `dify_trace` or `dify_context`.
  This is static graph evidence, not a live Dify API or executor.
- Agent packages: `agent_inventory`, then `agent_trace`, `agent_context`,
  or `agent_change_impact`. Commands are not launched. `allowed-tools` is
  not a grant.
- Mermaid flowcharts: `diagram_inventory`, then `diagram_trace` or
  `diagram_context`. Drawn arrows stay `declared_architecture`, not Calls.

Read [references/tool-routing.md](references/tool-routing.md) when selecting
among similar tools or reviewing transport evidence.

## Evidence rules

- Treat source spans, extractor identity, graph revision, relation type, and
  confidence as part of every finding.
- Distinguish static reachability from measured coverage. `coverage_map`
  only ingests a report; Quality is what builds `.weavatrix/coverage/lcov.info`.
- Confirm dead-code and clone candidates in source and framework registration
  points before editing.
- Preserve exact transport identity. Do not merge AMQP, RabbitMQ, NATS, Kafka,
  SNS/SQS, JMS, GraphQL, or gRPC evidence merely because operations share
  names such as `publish`, `send`, or `subscribe`.
- For dynamic JavaScript or Python dispatch, narrow with repository
  configuration, imports, call receivers, literals, runtime evidence, and
  source spans. Never guess a transport or call target.
- Use `output_format:"text"` for compact interaction and JSON for automation
  or retained evidence.

## Safety

The core is read-only and offline: it may read local source, Git objects,
coverage, and derived graph state, but it does not edit source or perform
network security scans. Use `weavatrix-refactor` only for explicitly approved
write plans and `weavatrix-online` only for explicitly approved network work.
