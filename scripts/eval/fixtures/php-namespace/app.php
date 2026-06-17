<?php
require_once __DIR__ . "/Util.php";

use Acme\Tools\Helper;
use function Acme\Tools\workhorse;

$h = new Helper();
echo $h->describe() . " " . workhorse(41) . "
";
