<?php
abstract class Shape {
    abstract public function area(): float;
}

class Square extends Shape {
    public function __construct(private float $side) {}
    public function area(): float { return $this->side * $this->side; }
}

class Circle extends Shape {
    public function __construct(private float $r) {}
    public function area(): float { return 3.14159 * $this->r * $this->r; }
}
