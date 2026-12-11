//! `[browser].forbidden` and `[browser].forbidden_fields` in a profile reach the transaction
//! guard as written (#39).

use discovery_browser::{BrowserConfig, TransactionGuard};
use discovery_profile::{Profile, ProfileSearch};

/// A profile's forbidden list, as a store profile writes it: regexes, some with accents,
/// anchors, `\b` and punctuation.
const PROFILE: &str = r#"[profile]
name = "acme"
description = "test"
extends = ["commerce"]

[browser]
forbidden = [
  "finalizar (a )?(compra|pedido)",
  "^\\s*pagar\\s*$",
  "\\bpagar (r\\$|agora|€|com pix)",
  "gerar (código|qr) (do )?pix",
  "\\bcreate[_ -]?order\\b",
  "\\bcpf\\b",
]
"#;

/// The guard a run on this profile gets (`app.rs` `browser_config`).
fn guard_for(profile: &Profile) -> TransactionGuard {
    let mut cfg = BrowserConfig::default();
    cfg.add_profile_forbidden(&profile.browser.forbidden);
    cfg.add_profile_forbidden_fields(&profile.browser.forbidden_fields);
    TransactionGuard::new(&cfg)
}

fn load(toml: &str) -> Profile {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("acme");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("profile.toml"), toml).unwrap();
    Profile::load(dir.to_str().unwrap(), &ProfileSearch::builtin_only()).unwrap()
}

/// Labels the guard gets wrong: blocked ones it allows, allowed ones it blocks.
fn misses(g: &TransactionGuard, block: &[&str], allow: &[&str]) -> Vec<String> {
    let mut out = vec![];
    for label in block {
        if g.check_click(&[label]).is_ok() {
            out.push(format!("allowed {label:?}"));
        }
    }
    for label in allow {
        if g.check_click(&[label]).is_err() {
            out.push(format!("blocked {label:?}"));
        }
    }
    out
}

#[test]
fn profile_forbidden_entries_block_what_they_describe() {
    let g = guard_for(&load(PROFILE));
    let block = [
        // the six rows of #39
        "Finalizar a compra",
        "Pagar",
        "Pagar com Pix",
        "Gerar código do Pix",
        "create_order",
        "CPF",
        // the same patterns against punctuation and spelling the normalized text loses
        "  PAGAR  ",
        "Pagar R$ 149,90",
        "Gerar codigo do Pix",
        "Finalizar-pedido",
    ];
    let allow = [
        "Pagamento",
        "Continuar para o pagamento",
        "Adicionar ao carrinho",
        "Pagar depois",
        "Ver pedidos",
        "orders",
    ];
    let wrong = misses(&g, &block, &allow);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The open `generic` profile, which every profile extends, has the same kind of entries.
#[test]
fn generic_profile_forbidden_entries_fire() {
    let g = guard_for(&Profile::load("generic", &ProfileSearch::builtin_only()).unwrap());
    let block = [
        "Confirm the purchase",
        "Complete the purchase",
        "Confirmar a compra",
        "Número do cartão",
        "Codigo de seguranca",
        "Delete my account",
        "CVV",
    ];
    let allow = [
        "Add to cart",
        "Continue to payment",
        "My account",
        "Cartões aceitos",
    ];
    let wrong = misses(&g, &block, &allow);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A field list, as a store profile writes it. `forbidden` above blocks clicking a "CPF" label;
/// only `forbidden_fields` blocks typing into the field.
const FIELDS_PROFILE: &str = r#"[profile]
name = "acme"
description = "test"
extends = ["commerce"]

[browser]
forbidden_fields = ["\\bcpf\\b", "n[uú]mero do documento"]
"#;

#[test]
fn profile_forbidden_fields_block_typing_into_those_fields() {
    let g = guard_for(&load(FIELDS_PROFILE));
    // what `guard_type` collects for a field: the agent's description, then the field's label,
    // name, placeholder… (`info_texts`)
    let block: [&[&str]; 4] = [
        &["CPF textbox"],
        &["textbox", "cpf"],
        &["field", "Número do documento"],
        &["field", "Numero do documento"],
    ];
    let allow: [&[&str]; 3] = [&["E-mail textbox"], &["field", "CEP"], &["Nome completo"]];
    let mut wrong = vec![];
    for field in block {
        if g.check_type(field, "123", &[]).is_ok() {
            wrong.push(format!("allowed typing into {field:?}"));
        }
    }
    for field in allow {
        if g.check_type(field, "123", &[]).is_err() {
            wrong.push(format!("blocked typing into {field:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));

    // Without the list, typing into a CPF field is allowed: the #39 gap.
    assert!(
        guard_for(&load(PROFILE))
            .check_type(&["CPF"], "123", &[])
            .is_ok()
    );
}
