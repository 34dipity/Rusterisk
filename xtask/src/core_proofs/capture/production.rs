use super::{kani_only, InputFile, ProofError};
use proc_macro2::{TokenStream, TokenTree};
use std::path::Path;
use syn::{
    ext::IdentExt,
    visit::{self, Visit},
};

pub(super) fn validate(files: &[InputFile]) -> Result<(), ProofError> {
    let source = Path::new("crates/core/src");
    let mut visitor = Production {
        arbitrary: syn::parse_str("cfg_attr(kani, derive(kani::Arbitrary))")
            .map_err(ProofError::Syntax)?,
        shared_fixture: syn::parse_str("cfg(any(test, kani))").map_err(ProofError::Syntax)?,
        changed: false,
    };
    for file in files {
        let Ok(path) = file.path.strip_prefix(source) else {
            continue;
        };
        if path == Path::new("proofs.rs") || path.starts_with("proofs") {
            continue;
        }
        let text = std::str::from_utf8(&file.bytes).map_err(|_| ProofError::Plan)?;
        if !text.contains("kani") {
            continue;
        }
        let syntax = syn::parse_file(text).map_err(ProofError::Syntax)?;
        visitor.visit_file(&syntax);
        if visitor.changed {
            return Err(ProofError::Harnesses);
        }
    }
    Ok(())
}

struct Production {
    arbitrary: syn::Meta,
    shared_fixture: syn::Meta,
    changed: bool,
}

fn mentions_kani(tokens: TokenStream) -> bool {
    tokens.into_iter().any(|token| match token {
        TokenTree::Ident(name) => name.unraw() == "kani",
        TokenTree::Group(group) => mentions_kani(group.stream()),
        TokenTree::Punct(_) | TokenTree::Literal(_) => false,
    })
}

impl<'ast> Visit<'ast> for Production {
    fn visit_item_mod(&mut self, module: &'ast syn::ItemMod) {
        if module.ident != "proofs"
            || module.content.is_some()
            || !matches!(module.attrs.as_slice(), [attribute] if kani_only(attribute))
        {
            visit::visit_item_mod(self, module);
        }
    }

    fn visit_impl_item_fn(&mut self, method: &'ast syn::ImplItemFn) {
        let fixture = matches!(method.attrs.as_slice(), [attribute]
            if kani_only(attribute) || method.sig.constness.is_some() && attribute.meta == self.shared_fixture);
        if fixture
            && matches!(&method.vis, syn::Visibility::Restricted(scope) if scope.path.is_ident("crate"))
        {
            self.visit_signature(&method.sig);
            self.visit_block(&method.block);
        } else {
            visit::visit_impl_item_fn(self, method);
        }
    }

    fn visit_attribute(&mut self, attribute: &'ast syn::Attribute) {
        if attribute.meta != self.arbitrary {
            if let syn::Meta::List(list) = &attribute.meta {
                self.changed |= mentions_kani(list.tokens.clone());
            }
            visit::visit_attribute(self, attribute);
        }
    }

    fn visit_macro(&mut self, value: &'ast syn::Macro) {
        self.changed |= mentions_kani(value.tokens.clone());
        visit::visit_macro(self, value);
    }

    fn visit_ident(&mut self, name: &'ast syn::Ident) {
        self.changed |= name.unraw() == "kani";
    }
}
