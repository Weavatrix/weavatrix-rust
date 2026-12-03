//! Bridge a statically resolved test request to an exact server registration.

mod client;
mod origin;
mod request;
mod routes;
mod script;

use crate::engine::RepositoryState;
use crate::operations::health::is_test_suite;
use blazingly_json::{Value, json};
use client::{Client, Site, resolve_path, script_language};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use weavatrix_graph::{Graph, NodeIndex, NodeKind, SourceSpan};

const MAX_SUITES: usize = 256;
const MAX_WITNESSES: usize = 3;
const MAX_TARGETS: usize = 5;

#[derive(Clone, Eq, PartialEq, Serialize)]
pub(super) struct Proof<'graph> {
    method: &'graph str,
    route: &'graph str,
    handler: &'graph str,
    registration: &'graph SourceSpan,
    client: Vec<Site>,
    path_shape: &'static str,
}

#[derive(Default)]
pub(super) struct Witnesses<'graph> {
    rows: Vec<Reached<'graph>>,
    truncated: bool,
}

#[derive(Serialize)]
struct Reached<'graph> {
    #[serde(flatten)]
    proof: Proof<'graph>,
    side: &'static str,
    reaches: Vec<Value>,
}

impl<'graph> Witnesses<'graph> {
    pub(super) fn add(&mut self, proof: &Proof<'graph>, witness: &super::Witness) {
        let side = if witness.historical {
            "baseline"
        } else {
            "candidate"
        };
        let mut target = json!({"change": witness.symbol, "via": witness.chain});
        if !witness.dispatch.is_empty() {
            target["dispatch"] = json!(witness.dispatch);
        }
        if let Some(row) = self
            .rows
            .iter_mut()
            .find(|row| row.proof == *proof && row.side == side)
        {
            if !row.reaches.contains(&target) {
                if row.reaches.len() < MAX_TARGETS {
                    row.reaches.push(target);
                } else {
                    self.truncated = true;
                }
            }
        } else if self.rows.len() < MAX_WITNESSES {
            self.rows.push(Reached {
                proof: proof.clone(),
                side,
                reaches: vec![target],
            });
        } else {
            self.truncated = true;
        }
    }

    pub(super) fn distance(&self) -> Option<usize> {
        self.rows.iter().map(|row| row.proof.client.len()).min()
    }

    pub(super) fn changes(&self) -> usize {
        self.rows
            .iter()
            .map(|row| row.reaches.len())
            .max()
            .unwrap_or(0)
    }

    pub(super) fn render(&self, output: &mut Value) {
        if !self.rows.is_empty() {
            let mut ranked = self.rows.iter().collect::<Vec<_>>();
            ranked
                .sort_by_key(|row| (std::cmp::Reverse(row.reaches.len()), row.proof.client.len()));
            let mut seen = Vec::new();
            ranked.retain(|row| {
                let prior = seen.len();
                for target in &row.reaches {
                    let key = (row.side, &target["change"]);
                    if !seen.contains(&key) {
                        seen.push(key);
                    }
                }
                seen.len() != prior
            });
            output["http_witnesses"] = json!(ranked);
            output["http_witnesses_truncated"] = json!(self.truncated);
        }
    }
}

type ByHandler<'graph> = BTreeMap<NodeIndex, BTreeMap<&'graph str, Proof<'graph>>>;

pub(super) struct Evidence<'a, 'graph> {
    state: &'a RepositoryState,
    reference: &'a str,
    changed: &'a [String],
    graph: &'graph Graph,
    endpoints: Vec<routes::Route<'graph>>,
    handlers: BTreeSet<NodeIndex>,
    requests: Option<ByHandler<'graph>>,
    capped: bool,
}

impl<'a, 'graph> Evidence<'a, 'graph> {
    pub(super) fn new(
        state: &'a RepositoryState,
        graph: &'graph Graph,
        reference: &'a str,
        changed: &'a [String],
    ) -> Self {
        let endpoints = routes::registered(graph);
        let handlers = endpoints
            .iter()
            .flat_map(|route| route.handlers.iter().map(|(index, _)| *index))
            .collect();
        Self {
            state,
            reference,
            changed,
            graph,
            endpoints,
            handlers,
            requests: None,
            capped: false,
        }
    }

    pub(super) fn at(
        &mut self,
        handler: NodeIndex,
        limits: &mut BTreeSet<&'static str>,
    ) -> Option<&BTreeMap<&'graph str, Proof<'graph>>> {
        if !self.handlers.contains(&handler) {
            return None;
        }
        if self.requests.is_none() {
            self.requests = Some(self.scan());
        }
        if self.capped {
            limits.insert("http_client_scan");
        }
        self.requests.as_ref()?.get(&handler)
    }

    fn scan(&mut self) -> ByHandler<'graph> {
        let files = self
            .graph
            .nodes()
            .iter()
            .filter(|node| node.kind == NodeKind::File)
            .map(|node| node.label.as_str())
            .collect::<BTreeSet<_>>();
        let mut suites = files
            .iter()
            .copied()
            .filter(|path| script_language(path).is_some() && is_test_suite(path))
            .collect::<Vec<_>>();
        suites.sort_by_key(|path| (!self.changed.iter().any(|item| item == *path), *path));
        let mut client = Client::new(self.state, self.reference, &files);
        let mut matches = ByHandler::new();
        self.capped = suites.len() > MAX_SUITES;
        for suite in suites.into_iter().take(MAX_SUITES) {
            client.scan(suite, &mut |request, chain, source| {
                let server = match request.server.as_deref() {
                    Some(import) => {
                        let Some(path) = resolve_path(&files, source, import) else {
                            return;
                        };
                        Some(path)
                    }
                    None => None,
                };
                let Some((route, index, registration)) =
                    routes::select(&self.endpoints, &request, server)
                else {
                    return;
                };
                let Some(handler) = self.graph.node_at(index) else {
                    return;
                };
                let by_file = matches.entry(index).or_default();
                if by_file
                    .get(suite)
                    .is_none_or(|old| chain.len() < old.client.len())
                {
                    by_file.insert(
                        suite,
                        Proof {
                            method: route.method,
                            route: route.path,
                            handler: handler.id.as_str(),
                            registration,
                            client: chain.to_vec(),
                            path_shape: if request.path.contains(request::DYNAMIC) {
                                "parameterized"
                            } else {
                                "literal"
                            },
                        },
                    );
                }
            });
            if client.capped() {
                self.capped = true;
                break;
            }
        }
        matches
    }
}
