struct S;
impl S {
    fn f(&self) -> &'static str {
        r#"raw
"#
    }
}
fn g() {}
