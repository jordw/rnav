//! Port of internal/codeindex/ondemand/parse_erb_test.go: ERB parser raw results.
mod bsupport;
use bsupport::s;
use parsers::erb::parse_erb;

fn erb_outline(src: &str) -> String {
    let mut b = String::new();
    for x in parse_erb(src.as_bytes()) {
        b += &format!("{} {} {}-{}\n", x.typ, s(&x.name), x.start_line, x.end_line);
    }
    b
}

fn assert_outline(got: &str, want: &str) {
    assert_eq!(got, want.trim_start_matches('\n'), "outline mismatch");
}

#[test]
fn parse_erb_template() {
    let src = r#"<% content_for :title, "Products" %>
<%# render "commented_out" %>
<%% render "literal" %>
<% content_for :sidebar do %>
  <%= render "shared/nav" %>
<% end %>
<%= form_with(model: @product) do |f| %>
  <% if @product.errors.any? %>
    <p>errors</p>
  <% end %>
  <% f.fields.each do |x| %><%= x %><% end %>
<% end %>
<% @products.each do |product| %>
  <%= render partial: "product", locals: { product: product } %>
<%- end -%>
<%= render Card::Component.new(title: "x") %>
<%= render @items %>
<% while more? do %>
  <% x.end %>
<% end %>
<%= render "shared/nav" %>
<%= render layout: "boxed" do %>
  body
<% end %>
<% content_for(:footer) do %>
<% end %>
"#;
    assert_outline(
        &erb_outline(src),
        "
section content_for:title 1-1
section content_for:sidebar 4-6
render render:shared/nav 5-5
block form_with 7-12
block f.fields.each 11-11
block @products.each 13-15
render render:product 14-14
render render:Card::Component 16-16
render render:@items 17-17
render render:shared/nav#2 21-21
render render:boxed 22-24
section content_for:footer 25-26
",
    );
}

#[test]
fn parse_erb_unclosed_and_junk() {
    // An unclosed block runs to the last tag rather than vanishing.
    assert_outline(&erb_outline("<% items.each do |i| %>\n<p>\n<%= i %>\n"), "\nblock items.each 1-3\n");
    for src in [
        "",
        "<%",
        "<%=",
        "%>",
        "<% end %>",
        "<% do %>",
        "<%= render %>",
        "<% content_for %>",
        "<% \"unterminated %>",
        "<% render( %>",
        "<%# never closed",
    ] {
        let _ = parse_erb(src.as_bytes());
        let _ = parsers::parse("x.html.erb", src.as_bytes());
    }
}
