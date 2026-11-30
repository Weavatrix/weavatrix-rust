use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use weavatrix_rust::Weavatrix;

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub(crate) struct Fixture {
    pub root: PathBuf,
}

impl Fixture {
    pub(crate) fn catalog() -> Self {
        let fixture = Self::empty();
        fixture.write(
            "out/Vault.sol/Vault.json",
            include_str!("../fixtures/web3/producer-vault.json"),
        );
        fixture.write(
            "app/abis/Vault.json",
            include_str!("../fixtures/web3/consumer-vault.json"),
        );
        fixture.write("app/events.ts", include_str!("../fixtures/web3/events.ts"));
        fixture.write(
            "contracts/Other.json",
            r#"[{"type":"function","name":"transfer","inputs":[{"name":"to","type":"address"},{"name":"amount","type":"uint256"}],"outputs":[{"type":"bool"}],"stateMutability":"nonpayable"}]"#,
        );
        fixture.write(
            "contracts/Copy.json",
            r#"[{"type":"function","name":"transfer","inputs":[{"name":"to","type":"address"},{"name":"amount","type":"uint256"}],"outputs":[{"type":"uint256"}],"stateMutability":"nonpayable"}]"#,
        );
        fixture.write("package.json", r#"{"name":"web3-fixtures"}"#);
        fixture
    }

    /// A Foundry-style project: two artifacts, four viem clients (one mixing
    /// several contract usages, one importing an artifact that is not
    /// there), a caller chain, and a file that touches no contract.
    pub(crate) fn vault_app() -> Self {
        let fixture = Self::empty();
        let vault = r#"{"abi":[
{"type":"function","name":"deposit","inputs":[{"name":"amount","type":"uint256"}],"outputs":[],"stateMutability":"nonpayable"},
{"type":"function","name":"withdraw","inputs":[{"name":"amount","type":"uint256"}],"outputs":[],"stateMutability":"nonpayable"},
{"type":"function","name":"totalAssets","inputs":[],"outputs":[{"name":"","type":"uint256"}],"stateMutability":"view"},
{"type":"function","name":"balanceOf","inputs":[{"name":"","type":"address"}],"outputs":[{"name":"","type":"uint256"}],"stateMutability":"view"},
{"type":"event","name":"Deposit","inputs":[{"name":"owner","type":"address","indexed":true},{"name":"amount","type":"uint256","indexed":false}],"anonymous":false}
],"bytecode":{"object":"0x"},"deployedBytecode":{"object":"0x"},"methodIdentifiers":{"deposit(uint256)":"b6b55f25"}}"#;
        let token = r#"{"abi":[
{"type":"function","name":"approve","inputs":[{"name":"spender","type":"address"},{"name":"amount","type":"uint256"}],"outputs":[{"name":"","type":"bool"}],"stateMutability":"nonpayable"},
{"type":"function","name":"balanceOf","inputs":[{"name":"","type":"address"}],"outputs":[{"name":"","type":"uint256"}],"stateMutability":"view"}
],"bytecode":{"object":"0x"},"deployedBytecode":{"object":"0x"},"methodIdentifiers":{"approve(address,uint256)":"095ea7b3"}}"#;
        fixture.write("out/Vault.sol/Vault.json", vault);
        fixture.write("out/Token.sol/Token.json", token);
        fixture.write(
            "package.json",
            r#"{"name":"vault-app","dependencies":{"viem":"2.21.0"}}"#,
        );
        for (path, source) in [
            (
                "web/src/deposit.ts",
                include_str!("../fixtures/web3/app/deposit.ts"),
            ),
            (
                "web/src/withdraw.ts",
                include_str!("../fixtures/web3/app/withdraw.ts"),
            ),
            (
                "web/src/balance.ts",
                include_str!("../fixtures/web3/app/balance.ts"),
            ),
            (
                "web/src/mixed.ts",
                include_str!("../fixtures/web3/app/mixed.ts"),
            ),
            ("web/src/ui.ts", include_str!("../fixtures/web3/app/ui.ts")),
            (
                "web/src/chain.ts",
                include_str!("../fixtures/web3/app/chain.ts"),
            ),
            (
                "web/src/unrelated.ts",
                include_str!("../fixtures/web3/app/unrelated.ts"),
            ),
        ] {
            fixture.write(path, source);
        }
        fixture
    }
    pub(crate) fn empty() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "weavatrix-web3-{}-{nonce}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&root).unwrap();
        Self { root }
    }

    pub(crate) fn write(&self, relative: &str, contents: &str) {
        let path = self.root.join(relative);
        fs::create_dir_all(path.parent().unwrap_or(Path::new("."))).unwrap();
        fs::write(path, contents).unwrap();
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

pub(crate) fn engine() -> (Fixture, Weavatrix) {
    let fixture = Fixture::catalog();
    let engine = Weavatrix::open(&fixture.root).unwrap();
    (fixture, engine)
}

pub(crate) fn vault_engine() -> (Fixture, Weavatrix) {
    let fixture = Fixture::vault_app();
    let engine = Weavatrix::open(&fixture.root).unwrap();
    (fixture, engine)
}

pub(crate) fn node_id(engine: &Weavatrix, kind: &str, label: &str, file: &str) -> String {
    engine
        .state()
        .graph()
        .nodes()
        .iter()
        .find(|node| {
            node.kind.as_str() == kind
                && node.label == label
                && node.span.as_ref().is_some_and(|span| span.file == file)
        })
        .unwrap_or_else(|| panic!("no {kind} {label} in {file}"))
        .id
        .as_str()
        .to_owned()
}

pub(crate) fn dump(value: &blazingly_json::Value) -> String {
    blazingly_json::to_string_pretty(value).unwrap_or_default()
}
