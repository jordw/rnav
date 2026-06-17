<?php
require_once __DIR__ . "/a.php";
require_once __DIR__ . "/b.php";
require_once __DIR__ . "/c.php";

echo call_a() . " " . call_b() . " " . call_c() . " " . helper(0) . "
";
