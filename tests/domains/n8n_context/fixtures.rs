//! Small repositories for `n8n_context`: an exported caller that names its
//! sub-workflow through a resource locator, and an n8n export beside Dify.

use crate::n8n_support::Fixture;
use weavatrix_rust::Weavatrix;

/// Shaped like a real n8n export: `workflowId` is a `__rl` resource locator
/// and the called export declares its id after its nodes.
const ORDER_SYNC: &str = r#"{
  "name": "Order Sync",
  "nodes": [
    {
      "parameters": { "path": "orders", "httpMethod": "POST" },
      "id": "a1",
      "name": "Order Webhook",
      "type": "n8n-nodes-base.webhook",
      "typeVersion": 2,
      "position": [0, 0]
    },
    {
      "parameters": { "workflowId": { "__rl": true, "value": "wf-enrich", "mode": "list" } },
      "id": "a8",
      "name": "Enrich",
      "type": "n8n-nodes-base.executeWorkflow",
      "typeVersion": 1.2,
      "position": [200, 0]
    }
  ],
  "connections": {
    "Order Webhook": { "main": [[{ "node": "Enrich", "type": "main", "index": 0 }]] }
  },
  "id": "wf-order-sync"
}
"#;

const ENRICH: &str = r#"{
  "name": "Enrich Customer",
  "nodes": [
    {
      "parameters": { "inputSource": "passthrough" },
      "id": "b1",
      "name": "When Executed",
      "type": "n8n-nodes-base.executeWorkflowTrigger",
      "typeVersion": 1.1,
      "position": [0, 0]
    },
    {
      "parameters": { "url": "https://crm.example/lookup", "options": {} },
      "id": "b2",
      "name": "CRM Call",
      "type": "n8n-nodes-base.httpRequest",
      "typeVersion": 4.2,
      "position": [200, 0]
    }
  ],
  "connections": {
    "When Executed": { "main": [[{ "node": "CRM Call", "type": "main", "index": 0 }]] }
  },
  "id": "wf-enrich"
}
"#;

const FORMAT: &str = r#"{
  "id": "wf-format",
  "name": "Format",
  "nodes": [
    {
      "id": "f1",
      "name": "Start",
      "type": "n8n-nodes-base.manualTrigger",
      "typeVersion": 1,
      "parameters": {}
    },
    {
      "id": "f2",
      "name": "Format Item",
      "type": "n8n-nodes-base.noOp",
      "typeVersion": 1,
      "parameters": {}
    }
  ],
  "connections": {
    "Start": { "main": [[{ "node": "Format Item", "type": "main", "index": 0 }]] }
  }
}
"#;

pub(super) fn realrepo() -> (Fixture, Weavatrix) {
    let fixture = Fixture::empty();
    fixture.write("workflows/order-sync.json", ORDER_SYNC);
    fixture.write("workflows/enrich.json", ENRICH);
    let engine = Weavatrix::open(&fixture.root).unwrap();
    (fixture, engine)
}

/// The Dify iteration fixture, which has a `Format Item` node, beside an
/// n8n export that has one too when `with_n8n_twin` is set.
pub(super) fn with_dify(with_n8n_twin: bool) -> (Fixture, Weavatrix) {
    let fixture = Fixture::empty();
    fixture.write(
        "dify/iteration-scope.yml",
        include_str!("../../fixtures/dify/iteration-scope.yml"),
    );
    fixture.write(
        "workflows/load-customer.json",
        include_str!("../../fixtures/n8n/load-customer.json"),
    );
    if with_n8n_twin {
        fixture.write("workflows/format.json", FORMAT);
    }
    let engine = Weavatrix::open(&fixture.root).unwrap();
    (fixture, engine)
}
