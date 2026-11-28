# Languages and repository surfaces

The native registry recognizes 24 named source surfaces across 92 registered
extensions. Support is evidence-specific: lossless source recovery does not
pretend to provide the same semantic depth as a typed adapter.

## Code and schema adapters

| Surface | Evidence extracted |
| --- | --- |
| Rust | modules, `use`/re-exports, items, impl ownership, traits, calls resolved through the module tree (bare names, `mod`/`use`/`pub use`/glob paths, `self`/`super`/`crate` paths, `Type::assoc()`, `self.method()`) including inside standard formatting macros, tests, Axum/Actix/Rocket-style routes |
| JavaScript / JSX | ESM/CommonJS imports and exports, declarations, members, calls, routes, event clients, and package frameworks (Next.js, Nuxt, React Native, Expo, Electron, Nest, Express, Fastify, and the other package.json frameworks) |
| TypeScript / TSX | JavaScript evidence plus interfaces, type-only coupling, aliases, and typed member ownership |
| Python | imports, declarations, classes, calls, decorators, Django/Flask/FastAPI routes, PyTorch and other ML framework imports, `nn.Module` models, and messaging |
| Go | packages, imports resolved through `go.mod` module paths, declarations, receivers, package-scoped calls, HTTP, and gRPC evidence |
| Java | packages, classes, methods, inheritance, Spring endpoints, JMS, and event clients |
| C# | namespaces, types, members, calls, attributes, and routes |
| C | includes, declarations, functions, calls, and bindings into Java (JNI), Go (cgo), C# (P/Invoke), Python (pybind11, nanobind, cffi), Node (node-addon), and Rust (cxx) |
| C++ | C evidence plus namespace/class structure, native frameworks (Qt, Boost, OpenCV, Unreal, Godot, SDL, GTK, gRPC, CUDA, JUCE, and the other include markers), and cpp-httplib, Crow, Drogon, and oatpp routes |
| SQL | schemas, tables, fields, statements, and host references |
| Bash / Zsh | commands, functions, variable references, and script structure |
| Swift | same-module files, imports, types, heritage, calls, URLSession/WebSocket client routes, and an App Store `@main` entry |
| Solidity | contracts, functions, events, and calls |

## Contracts and configuration

| Surface | Evidence extracted |
| --- | --- |
| GraphQL | schema types, fields, root operations, executable calls, fragments, and referenced return types |
| Protobuf / gRPC | packages, messages, enums, services, RPC input/output types, and unary/client/server/bidirectional streaming modes |
| JSON / JSONC | lossless syntax plus recognized package, compiler, architecture, and application configuration; after parse, n8n workflow JSON is a domain, not a second `.json` adapter |
| YAML / Kubernetes | documents, deployment resources, services, workloads, images, ports, and configuration links; after parse, Dify DSL is a domain, not a second `.yml` adapter |
| Terraform / HCL | blocks, resources, providers, variables, outputs, references, and deployment evidence |
| XML | elements, attributes, configuration structure, Info.plist and ExportOptions application identity, and AndroidManifest.xml |

## Documents and UI sources

| Surface | Evidence extracted |
| --- | --- |
| HTML / Vue / Svelte | lossless markup structure, elements, attributes, embedded links, and component-facing context |
| CSS / SCSS / Sass / Less | selectors, declarations, imports, variables, and lossless style syntax |
| Markdown / MDX | headings, links, code fences, embedded JSX boundaries, document structure, and recognized Mermaid flowchart regions after parse |
| Mermaid | standalone `.mmd`/`.mermaid` flowcharts: native IDs, labels, subgraphs, and `declared_architecture` arrows |
| reStructuredText | sections, directives, links, and source-preserving document structure |
| AsciiDoc | sections, attributes, includes, links, and source-preserving document structure |

## Cross-surface domain evidence

Adapters and operation passes connect source facts to repository domains:

- Mermaid flowchart regions as `declared_architecture`, never as production
  calls;
- HTTP route handlers, mount chains, client calls, and cross-repository
  contracts; a client and a server of the same `METHOD /path` share one endpoint;
- App Store targets, StoreKit products, entitlements, privacy manifests, Android
  applications, and framework/application nodes (`FRAMEWORK`, `APP`, `MODEL`);
- C and C++ frameworks and the same framework node from the other language that
  binds them. Studio specs share those nodes: Visual Studio (`.sln`, `.vcxproj`),
  Qt (`.pro`, `.pri`), Unreal (`.uproject`, `.uplugin`), JUCE (`.jucer`), Godot
  (`.gdextension`), Unity (`.asmdef`), CMake (`.cmake`), Code::Blocks (`.cbp`),
  and Xcode (`.xcconfig`). `CMakeLists.txt`, `Makefile`, `meson.build`, and
  `conanfile.txt` are read by file name. `vcpkg.json` names the vcpkg app;
- GraphQL operations and referenced schema types;
- Protobuf messages, gRPC services, methods, and streaming modes;
- Kafka, RabbitMQ/AMQP, JMS, NATS, SQS, and SNS producers, consumers, topics,
  queues, exchanges, and bindings;
- MongoDB usage, package manifests, lockfiles, architecture contracts, and
  measured coverage artifacts.

## Precision boundary

Parsed syntax, manifests, and exact spans are deterministic. Cross-file
resolution uses language scope, imports, aliases, ownership, re-export chains,
module paths, and callable kinds.

Dynamic dispatch that cannot be proven stays unresolved. An ambiguous name is
not connected to an arbitrary same-named symbol. Static reachability is not
reported as measured coverage, and optional evidence that is absent remains
explicitly absent.

A Rust call binds only to a name the referencing file can name through the
module tree it declares: `mod` items (including `#[path]`, `mod.rs` and
`name.rs`, and the directory of a `tests/`, `benches/`, `examples/` or
`src/bin/` target root), `use` declarations with their aliases, `pub use`
re-exports, unambiguous glob imports, and `crate`, `self` and `super` paths.
As in rustc, a file loaded through `#[path]` keeps its own `mod` items beside
it, like a `mod.rs`, and a `#[path]` inside an inline module starts from that
module's directory. A local binding shadows a same-named item.
`spans::trim_pairs(..)` and `workflow::change_impact(..)` through a
re-export are calls. `Analyzer::default()` binds to the method of the impl
whose self type is the `Analyzer` the path names; a same-named type elsewhere,
or a method only a derive provides, is not it. `self.method()` binds to a
method of the enclosing impl's file. `values.push(item)` is `Vec::push`: a
method call on any other receiver stays unresolved, because the receiver type
is not inferred. A bare name never binds to a method, and a name the file sees
only through the prelude, the standard library or another crate (`Result`,
`Option`, `serde_json::Value`) never binds to a repository item that shares
it.

A Go name binds in package scope. A call through the import of a package
outside the repository (`fmt.Errorf`, `json.Marshal`, `rand.Shuffle` from
`math/rand/v2`) never binds to a repository symbol; through a repository
package it binds only inside that package's directory, located from the
module path in `go.mod`. A call on a value (`t.Errorf`, `mu.Lock`) binds to a
method of the same file, else the one method of that name in its package,
else the one in the repository packages the file imports. That last step is
a name match: it can bind `err.Error()` or `t.Run()` to the only repository
method of that name. A bare call is the file's, its package's or a
dot-imported package's function, never a method.

## Lossless guarantee

`weavatrix-parse` preserves every source byte in its token stream. Release
tests assert byte-for-byte round trips, malformed-input behavior, exact fact
spans, real-repository digests, GraphQL/Protobuf fixtures, and integration
through the repository engine.

New adapters must provide:

- malformed and incomplete input tests;
- exact facts and source spans;
- lossless round-trip evidence;
- real-repository regression fixtures;
- operation-level integration coverage.
