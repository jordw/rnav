<?php
require_once __DIR__ . "/Chain.php";

$m = new MemoryStore();
echo $m->fetch() . "
";
$m->flush();
echo "[" . $m->fetch() . "]
";
