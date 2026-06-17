<?php
class Engine {
    final public function start(): string { return "vroom"; }
    public function rev(): string { return $this->start() . "!"; }
}
