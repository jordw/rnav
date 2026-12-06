//! Port of internal/codeindex/ondemand/parse_php_test.go: PHP parser raw results.
mod bsupport;
use bsupport::*;
use parsers::php::parse_php;

#[test]
fn parse_php_fixture() {
    let src = r#"<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Support\Collection as Items;

// class Fake
/* interface AlsoFake */

class Widget extends Model implements Serializable
{
    private string $name;

    public function __construct(string $name)
    {
        $this->name = $name;
    }

    // PHP 8 attribute on method — parser skips #[...] and records getName normally
    #[Route('/api')]
    public function getName(): string
    {
        $s = "class Fake {}";
        return $this->name;
    }

    public static function create(string $name): self
    {
        return new self($name);
    }

    abstract public function doWork(): void;
}

interface Drawable
{
    public function draw(): void;
}

trait Cacheable
{
    public function cache(): void {}
}

enum Status: string
{
    case Active = 'active';
    case Inactive = 'inactive';

    public function label(): string
    {
        return $this->value;
    }
}

function freeFunction(int $x): int
{
    return $x + 1;
}

// PHP 8.2 readonly class — "readonly" is a modifier; parser produces "class"
readonly class Config
{
    public function __construct(public string $name) {}
}
"#;
    let r = parse_php(src.as_bytes());
    assert_types_names(
        &r.symbols,
        &[
            ("class", "Widget"),
            ("field", "name"),
            ("function", "__construct"),
            ("function", "getName"),
            ("function", "create"),
            ("function", "doWork"),
            ("class", "Drawable"),
            ("function", "draw"),
            ("class", "Cacheable"),
            ("function", "cache"),
            ("class", "Status"),
            ("function", "label"),
            ("function", "freeFunction"),
            ("class", "Config"),
            ("function", "__construct"),
        ],
    );
    assert_none_named(&r.symbols, &["Fake", "AlsoFake"]);
    assert_eq!(
        paths(r.imports.iter().map(|i| &i.path)),
        ["Illuminate\\Database\\Eloquent\\Model", "Illuminate\\Support\\Collection"]
    );
}

#[test]
fn parse_php_property_decl_shapes() {
    let src = r#"<?php
class Lib {
    public static int $counter = 0;
    private $bare;
    protected ?string $maybeName = null;
    static $staticOnly;
    var $legacy;
    public readonly string $immutable;
    public string|int $unionTyped = 0;
    public ?Foo\Bar $namespaced;

    public static function compute(): int { return self::$counter; }
    abstract public function noProperty(): void;
    final public function alsoNoProperty(): void {}
}
"#;
    let r = parse_php(src.as_bytes());
    let got: Vec<String> = r.symbols.iter().filter(|x| x.typ == "field").map(|x| s(&x.name)).collect();
    assert_eq!(
        got,
        ["counter", "bare", "maybeName", "staticOnly", "legacy", "immutable", "unionTyped", "namespaced"]
    );
}
