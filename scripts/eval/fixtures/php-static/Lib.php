<?php
class Lib {
    const SCALE = 2;
    public static int $counter = 0;
    public static function compute(int $x): int { return $x * 2; }
    public static function double(int $x): int { return $x * self::SCALE; }
    public static function tally(): int { return Lib::$counter; }
}
