use crate::{timer_policy, Finding};
use proc_macro2::{TokenStream, TokenTree};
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
    "Connection::Numeric",
    "Destination::Registered",
    "Disconnection::Legacy",
    "TargetHost::Address",
];

// Settings that hold an address of this server.
const LISTENERS: &[&str] = &["bind", "external_media_address"];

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

fn listener(expression: &syn::Expr) -> bool {
    matches!(
        expression,
        syn::Expr::Field(field)
            if matches!(&field.member, syn::Member::Named(name) if listed(LISTENERS, name))
    )
}

fn checked(function: &syn::Expr) -> bool {
    let syn::Expr::Path(function) = function else {
        return false;
    };
    let mut segments = function.path.segments.iter().rev();
    segments.next().is_some_and(|name| name.ident == "new")
        && segments
            .next()
            .is_some_and(|name| name.ident == "ReachableAddress")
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

    // A macro body stays unparsed, so this walks its tokens for the same settings.
    fn tokens(&mut self, stream: TokenStream) {
        let mut member = false;
        for tree in stream {
            match tree {
                TokenTree::Ident(name) => {
                    if member && listed(LISTENERS, &name) {
                        self.reject(&name.to_string());
                    }
                    member = false;
                }
                TokenTree::Punct(punct) => member = punct.as_char() == '.',
                TokenTree::Group(group) => {
                    self.tokens(group.stream());
                    member = false;
                }
                TokenTree::Literal(_) => member = false,
            }
        }
    }
}

impl<'ast> Visit<'ast> for Policy {
    fn visit_item_mod(&mut self, node: &'ast syn::ItemMod) {
        if !timer_policy::test_only(&node.attrs) {
            visit::visit_item_mod(self, node);
        }
    }

    fn visit_item_fn(&mut self, node: &'ast syn::ItemFn) {
        if !timer_policy::test_only(&node.attrs) {
            visit::visit_item_fn(self, node);
        }
    }

    fn visit_impl_item_fn(&mut self, node: &'ast syn::ImplItemFn) {
        if !timer_policy::test_only(&node.attrs) {
            visit::visit_impl_item_fn(self, node);
        }
    }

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

    fn visit_field_pat(&mut self, node: &'ast syn::FieldPat) {
        if matches!(&node.member, syn::Member::Named(name) if listed(LISTENERS, name)) {
            self.reject("a pattern that reads a listener setting");
        }
        visit::visit_field_pat(self, node);
    }

    fn visit_expr_field(&mut self, node: &'ast syn::ExprField) {
        if let syn::Member::Named(name) = &node.member {
            if listed(LISTENERS, name) {
                self.reject(&name.to_string());
            }
        }
        visit::visit_expr_field(self, node);
    }

    // The constructor checks the setting that it receives.
    fn visit_expr_call(&mut self, node: &'ast syn::ExprCall) {
        if checked(&node.func) {
            for argument in node.args.iter().filter(|argument| !listener(argument)) {
                self.visit_expr(argument);
            }
        } else {
            visit::visit_expr_call(self, node);
        }
    }

    fn visit_expr_binary(&mut self, node: &'ast syn::ExprBinary) {
        let compares = matches!(node.op, syn::BinOp::Eq(_) | syn::BinOp::Ne(_));
        for side in [&node.left, &node.right] {
            if !(compares && listener(side)) {
                self.visit_expr(side);
            }
        }
    }

    fn visit_expr_assign(&mut self, node: &'ast syn::ExprAssign) {
        if !listener(&node.left) {
            self.visit_expr(&node.left);
        }
        self.visit_expr(&node.right);
    }

    fn visit_macro(&mut self, node: &'ast syn::Macro) {
        self.tokens(node.tokens.clone());
        visit::visit_macro(self, node);
    }
}
