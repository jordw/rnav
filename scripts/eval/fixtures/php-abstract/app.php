<?php
require_once __DIR__ . "/Shape.php";

$sq = new Square(4.0);
$ci = new Circle(2.0);
echo $sq->area() . " / " . $ci->area() . "
";
