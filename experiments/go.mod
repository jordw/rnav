module github.com/jordw/rnav/experiments

go 1.24

require github.com/jordw/rnav v0.0.0

// The experiments measure this checkout's rnav, internals included (Go's
// internal rule is by import path, and this module sits under rnav's).
replace github.com/jordw/rnav => ../
