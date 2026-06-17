<?php
require_once __DIR__ . "/Counter.php";

function run(): int {
    $c = new Counter();
    $c->increment();
    $c->increment();
    return $c->value() + $c->bump();
}

echo run() . "
";
