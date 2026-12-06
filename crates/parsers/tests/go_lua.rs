//! Port of internal/codeindex/ondemand/parse_lua_test.go: Lua parser raw results.
mod bsupport;
use bsupport::*;
use parsers::lua::parse_lua;

#[test]
fn parse_lua_fixture() {
    let src = r#"-- line comment, should not produce symbols
--[[ block comment
  function Fake() end
]]

-- Simple top-level function
function greet(name)
  print("Hello, " .. name)
end

-- Local function
local function helper(x)
  return x * 2
end

-- Module-style dot-syntax
function M.render(ctx)
  -- inner function should NOT appear
  local function inner()
    return 1
  end
  return inner()
end

-- Method syntax (colon)
function MyClass:init(val)
  self.val = val
end

-- Require imports
local json = require("cjson")
local utils = require 'myapp.utils'
local _ = require("socket.http")

-- Control flow blocks (should not confuse end tracking)
function compute(n)
  if n > 0 then
    for i = 1, n do
      -- nothing
    end
  end
  return n
end

-- Function inside string (should not match)
local s = "function FakeStr() end"
local s2 = [[
function FakeLong() end
]]
"#;
    let r = parse_lua(src.as_bytes());
    assert_types_names(
        &r.symbols,
        &[
            ("function", "greet"),
            ("function", "helper"),
            ("function", "render"),
            ("method", "init"),
            ("function", "compute"),
        ],
    );
    assert_none_named(&r.symbols, &["Fake", "FakeStr", "FakeLong", "inner"]);
    assert_eq!(paths(r.imports.iter().map(|i| &i.path)), ["cjson", "myapp.utils", "socket.http"]);
    for x in &r.symbols {
        assert!(x.end_line != 0, "{} has EndLine=0", s(&x.name));
        assert!(x.end_line >= x.start_line, "{}: EndLine < StartLine", s(&x.name));
    }
}

#[test]
fn parse_lua_long_string_comment() {
    let src = "--[==[
function Fake() end
]==]

function real() end
";
    let r = parse_lua(src.as_bytes());
    let names: Vec<String> = r.symbols.iter().map(|x| s(&x.name)).collect();
    assert_eq!(names, ["real"]);
}

#[test]
fn parse_lua_module_dot() {
    let r = parse_lua(b"function a.b.c(x) return x end");
    let names: Vec<String> = r.symbols.iter().map(|x| s(&x.name)).collect();
    assert_eq!(names, ["c"]);
}

#[test]
fn parse_lua_require_variants() {
    let src = r#"
require("foo")
require 'bar'
local x = require("baz.qux")
"#;
    let r = parse_lua(src.as_bytes());
    assert_eq!(paths(r.imports.iter().map(|i| &i.path)), ["foo", "bar", "baz.qux"]);
}
