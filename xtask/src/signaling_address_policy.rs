use crate::{timer_policy, Finding};
use std::path::Path;
use syn::visit::{self, Visit};

const RAW: &[&str] = &[
    "IpAddr",
    "Ipv4Addr",
    "Ipv6Addr",
    "SocketAddr",
    "SocketAddrV4",
    "SocketAddrV6",
    "ToSocketAddrs",
];

// A raw address under one of these names belongs to the peer or only compares listeners.
const NAMED: &[&str] = &["bound", "peer", "remote", "requested", "resolved_peer"];
const VARIANTS: &[&str] = &[
    "Destination::Registered",
    "Disconnection::Legacy",
    "TargetHost::Address",
];

/// Whether the rule covers a source file: production signaling code outside the checked constructor.
pub fn covers(path: &Path) -> bool {
    path.starts_with("crates/sip/src")
        && path != Path::new("crates/sip/src/reachable_address.rs")
        && timer_policy::production(path)
}

/// Finds each local address that signaling code could write into a message without a check.
pub fn inspect(source: &str) -> Result<Vec<Finding>, syn::Error> {
    let file = syn::parse_file(source)?;
    let mut policy = Policy {
        findings: Vec::new(),
    };
    policy.visit_file(&file);
    Ok(policy.findings)
}

struct Policy {
    findings: Vec<Finding>,
}

struct RawAddress {
    found: bool,
}

impl<'ast> Visit<'ast> for RawAddress {
    fn visit_path_segment(&mut self, node: &'ast syn::PathSegment) {
        self.found |= listed(RAW, &node.ident);
        visit::visit_path_segment(self, node);
    }
}

fn listed(names: &[&str], name: &syn::Ident) -> bool {
    names.iter().any(|listed| name == listed)
}

fn raw(kind: &syn::Type) -> bool {
    let mut address = RawAddress { found: false };
    address.visit_type(kind);
    address.found
}

impl Policy {
    fn reject(&mut self, name: &str) {
        self.findings.push(Finding {
            rule: "unchecked-local-address",
            detail: format!("{name}: pass a ReachableAddress, or name the peer that sent it"),
        });
    }

    fn fields(&mut self, owner: &str, fields: &syn::Fields) {
        for field in fields {
            if !raw(&field.ty) {
                continue;
            }
            match &field.ident {
                Some(name) if listed(NAMED, name) => {}
                Some(name) => self.reject(&format!("{owner}::{name}")),
                None if VARIANTS.contains(&owner) => {}
                None => self.reject(owner),
            }
        }
    }
}

impl<'ast> Visit<'ast> for Policy {
    fn visit_item_struct(&mut self, node: &'ast syn::ItemStruct) {
        self.fields(&node.ident.to_string(), &node.fields);
    }

    fn visit_item_enum(&mut self, node: &'ast syn::ItemEnum) {
        for variant in &node.variants {
            self.fields(
                &format!("{}::{}", node.ident, variant.ident),
                &variant.fields,
            );
        }
    }

    fn visit_item_type(&mut self, node: &'ast syn::ItemType) {
        if raw(&node.ty) {
            self.reject(&node.ident.to_string());
        }
    }

    fn visit_use_rename(&mut self, node: &'ast syn::UseRename) {
        if listed(RAW, &node.ident) {
            self.reject(&node.rename.to_string());
        }
    }

    // Parameters, closure parameters, and annotated bindings all name their type here.
    fn visit_pat_type(&mut self, node: &'ast syn::PatType) {
        if raw(&node.ty) {
            if let syn::Pat::Ident(name) = &*node.pat {
                if !listed(NAMED, &name.ident) {
                    self.reject(&name.ident.to_string());
                }
            } else {
                self.reject("pattern");
            }
        }
        visit::visit_pat_type(self, node);
    }
}
