<?php
namespace Acme\Tools;

class Helper {
    public function describe(): string { return "helper"; }
}

function workhorse(int $x): int { return $x + 1; }
