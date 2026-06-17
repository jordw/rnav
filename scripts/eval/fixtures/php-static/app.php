<?php
require_once __DIR__ . "/Lib.php";

function run(): int {
    Lib::$counter = 7;
    return Lib::compute(5) + Lib::double(3) + Lib::tally();
}

echo run() . "
";
