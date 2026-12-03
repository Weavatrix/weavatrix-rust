//! Lossless language adapters backed by `weavatrix-parse`.

mod convert;
mod domains;
mod go_grpc;
mod kinds;
mod next_route;
mod node_http;
mod script;
mod swift;
#[cfg(test)]
mod tests;

use super::{FileFacts, Language, LanguageAdapter, SourceFile};
use crate::model::Result;

/// One language served by the lossless parser.
pub struct TokenizedAdapter {
    language: Language,
    parse: weavatrix_parse::Language,
    extensions: &'static [&'static str],
}

impl TokenizedAdapter {
    /// Every language the lossless parser extracts structure from.
    pub fn defaults() -> impl Iterator<Item = Self> {
        use weavatrix_parse::Language as Parsed;
        [
            (
                Language::JavaScript,
                Parsed::JavaScript,
                &["js", "jsx", "mjs", "cjs"][..],
            ),
            (
                Language::TypeScript,
                Parsed::TypeScript,
                &["ts", "tsx", "mts", "cts"][..],
            ),
            // The syn adapter wins with `lang-rust`; this remains the
            // dependency-light fallback for no-default-feature builds.
            (Language::Rust, Parsed::Rust, &["rs"][..]),
            (Language::Python, Parsed::Python, &["py", "pyi"][..]),
            (Language::Go, Parsed::Go, &["go"][..]),
            (Language::Java, Parsed::Java, &["java"][..]),
            (Language::CSharp, Parsed::CSharp, &["cs"][..]),
            (Language::C, Parsed::C, &["c", "h"][..]),
            (
                Language::Cpp,
                Parsed::Cpp,
                &[
                    "cc", "cpp", "cxx", "hh", "hpp", "hxx", "inl", "ipp", "cu", "cuh", "mm", "ixx",
                    "cppm",
                ][..],
            ),
            (Language::Sql, Parsed::Sql, &["sql", "psql"][..]),
            (Language::Bash, Parsed::Bash, &["sh", "bash", "zsh"][..]),
            (Language::Swift, Parsed::Swift, &["swift"][..]),
            (
                Language::Custom("solidity".to_owned()),
                Parsed::Solidity,
                &["sol"][..],
            ),
            (
                Language::Custom("html".to_owned()),
                Parsed::Html,
                &["html", "htm", "xhtml", "vue", "svelte"][..],
            ),
            (
                Language::Custom("css".to_owned()),
                Parsed::Css,
                &["css"][..],
            ),
            (
                Language::Custom("css".to_owned()),
                Parsed::Scss,
                &["scss", "sass", "less"][..],
            ),
            (
                Language::Custom("terraform".to_owned()),
                Parsed::Terraform,
                &["tf", "tfvars", "hcl"][..],
            ),
            (
                Language::Custom("xml".to_owned()),
                Parsed::Xml,
                &[
                    "xml", "xsd", "xsl", "xslt", "csproj", "props", "targets", "plist",
                ][..],
            ),
            (
                Language::Custom("markdown".to_owned()),
                Parsed::Markdown,
                &["md", "markdown", "mdown", "mkd", "mkdn"][..],
            ),
            (
                Language::Custom("markdown".to_owned()),
                Parsed::Mdx,
                &["mdx"][..],
            ),
            (
                Language::Custom("rst".to_owned()),
                Parsed::ReStructuredText,
                &["rst"][..],
            ),
            (
                Language::Custom("asciidoc".to_owned()),
                Parsed::AsciiDoc,
                &["adoc", "asciidoc", "asc"][..],
            ),
        ]
        .into_iter()
        .map(|(language, parse, extensions)| Self {
            language,
            parse,
            extensions,
        })
    }
}

impl LanguageAdapter for TokenizedAdapter {
    fn language(&self) -> Language {
        self.language.clone()
    }

    fn extensions(&self) -> &'static [&'static str] {
        self.extensions
    }

    fn extractor(&self) -> &'static str {
        "weavatrix.parse.tokens"
    }

    fn parse(&self, source: SourceFile<'_>) -> Result<FileFacts> {
        let mut parsed = weavatrix_parse::extract(source.text, self.parse);
        let script = is_script(self.parse);
        let tokens = if script {
            weavatrix_parse::tokenize_lite(source.text, self.parse)
        } else {
            Vec::new()
        };
        let routes = script.then(|| script::repair(&mut parsed, source.text, self.parse, &tokens));
        let mut facts = convert::convert(
            &parsed,
            source.path,
            source.text,
            self.parse,
            &tokens,
            routes.as_ref(),
        );
        if matches!(
            self.parse,
            weavatrix_parse::Language::Markdown | weavatrix_parse::Language::Mdx
        ) {
            if let Some(skill) = super::agent::analyze_skill(source.path, source.text) {
                facts.symbols.extend(skill.symbols);
                facts.domains.extend(skill.domains);
                facts.diagnostics.extend(skill.diagnostics);
                facts.references.extend(skill.references);
                facts.bound_edges.extend(skill.bound_edges);
            }
            if let Some(diagram) = super::mermaid::analyze_markdown(source.path, source.text) {
                facts.symbols.extend(diagram.symbols);
                facts.domains.extend(diagram.domains);
                facts.diagnostics.extend(diagram.diagnostics);
                facts.references.extend(diagram.references);
                facts.bound_edges.extend(diagram.bound_edges);
            }
        }
        if matches!(
            self.parse,
            weavatrix_parse::Language::Python
                | weavatrix_parse::Language::JavaScript
                | weavatrix_parse::Language::TypeScript
        ) && let Some(regs) = super::agent::analyze_sdk(source.path, source.text)
        {
            facts.symbols.extend(regs.symbols);
            facts.domains.extend(regs.domains);
            facts.diagnostics.extend(regs.diagnostics);
        }
        if is_script(self.parse) {
            super::web3::overlay_clients(source.path, source.text, &mut facts);
        }
        if self.parse == weavatrix_parse::Language::Xml {
            super::appstore::augment_plist(&mut facts, source.path, source.text);
        }
        if self.parse == weavatrix_parse::Language::Swift {
            super::appstore::augment_swift(&mut facts, source.path, source.text);
        }
        super::frameworks::augment_source(&mut facts, source.path, source.text);
        Ok(facts)
    }
}

/// JavaScript and TypeScript, whose parser facts the script pass corrects.
fn is_script(parse: weavatrix_parse::Language) -> bool {
    matches!(
        parse,
        weavatrix_parse::Language::JavaScript | weavatrix_parse::Language::TypeScript
    )
}
