use proc_macro::TokenStream;
use quote::quote;
use syn::{Error, ItemImpl, ItemTrait, parse_macro_input, parse_quote, spanned::Spanned};

fn reject_args(attr: TokenStream, name: &str) -> Option<TokenStream> {
    if attr.is_empty() {
        return None;
    }
    let attr = proc_macro2::TokenStream::from(attr);
    Some(
        Error::new(attr.span(), format!("#[{name}] takes no arguments"))
            .to_compile_error()
            .into(),
    )
}

#[proc_macro_attribute]
pub fn structural(attr: TokenStream, item: TokenStream) -> TokenStream {
    if let Some(err) = reject_args(attr, "structural") {
        return err;
    }
    let mut tr = parse_macro_input!(item as ItemTrait);

    if !tr.generics.params.is_empty() {
        return Error::new(
            tr.generics.span(),
            "#[structural] does not support generic traits",
        )
        .to_compile_error()
        .into();
    }

    tr.colon_token.get_or_insert_with(Default::default);
    tr.supertraits
        .push(parse_quote!(::dyn_structural::erased_serde::Serialize));

    let ident = &tr.ident;
    quote! {
        #tr

        ::dyn_structural::erased_serde::serialize_trait_object!(#ident);

        impl<'de> ::dyn_structural::serde::Deserialize<'de>
            for ::std::boxed::Box<dyn #ident>
        {
            fn deserialize<D>(d: D) -> ::std::result::Result<Self, D::Error>
            where
                D: ::dyn_structural::serde::Deserializer<'de>,
            {
                ::dyn_structural::deserialize_dyn::<dyn #ident, D>(d)
            }
        }
    }
    .into()
}

#[proc_macro_attribute]
pub fn register(attr: TokenStream, item: TokenStream) -> TokenStream {
    if let Some(err) = reject_args(attr, "register") {
        return err;
    }
    let imp = parse_macro_input!(item as ItemImpl);

    let Some((_, trait_path, _)) = &imp.trait_ else {
        return Error::new(
            imp.span(),
            "#[register] must be placed on `impl Trait for Type`",
        )
        .to_compile_error()
        .into();
    };
    if !imp.generics.params.is_empty() {
        return Error::new(
            imp.generics.span(),
            "#[register] does not support generic impls",
        )
        .to_compile_error()
        .into();
    }

    let self_ty = &imp.self_ty;
    let name = quote!(#self_ty).to_string().replace(' ', "");

    quote! {
        #imp

        ::dyn_structural::inventory::submit! {
            ::dyn_structural::Candidate {
                trait_id: ::std::any::TypeId::of::<dyn #trait_path>,
                name: #name,
                try_de: |v| {
                    <#self_ty as ::dyn_structural::serde::Deserialize>::deserialize(v)
                        .map(|x| {
                            let b: ::std::boxed::Box<dyn #trait_path> = ::std::boxed::Box::new(x);
                            ::std::boxed::Box::new(b) as ::std::boxed::Box<dyn ::std::any::Any>
                        })
                },
            }
        }
    }
    .into()
}
