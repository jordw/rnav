package ondemand

import (
	"fmt"
	"strings"
	"testing"
)

func erbOutline(src string) string {
	var b strings.Builder
	for _, s := range ParseERB([]byte(src)) {
		fmt.Fprintf(&b, "%s %s %d-%d\n", s.Type, s.Name, s.StartLine, s.EndLine)
	}
	return b.String()
}

func TestParseERB_Template(t *testing.T) {
	src := `<% content_for :title, "Products" %>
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
`
	assertOutline(t, erbOutline(src), `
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
`)
}

func TestParseERB_UnclosedAndJunk(t *testing.T) {
	// An unclosed block runs to the last tag rather than vanishing.
	assertOutline(t, erbOutline("<% items.each do |i| %>\n<p>\n<%= i %>\n"), `
block items.each 1-3
`)
	for _, src := range []string{
		"", "<%", "<%=", "%>", "<% end %>", "<% do %>", "<%= render %>", "<% content_for %>",
		"<% \"unterminated %>", "<% render( %>", "<%# never closed",
	} {
		_ = ParseERB([]byte(src))
		_ = Parse("x.html.erb", []byte(src))
	}
}
