package main

import (
	"math/bits"
	"sync"

	"github.com/jordw/rnav/internal/codeindex/store"
)

// extractFixed is store.ExtractTrigrams with one fix, found by the spike:
// rnav appends a bitset byte to `dirty` once per newly set bit, and then
// emits every set bit of that byte once per dirty entry, so a trigram can be
// emitted up to 8 times (~1.9x the unique count on real repos).
// BuildPostings dedups, so the index is correct; the duplicates only cost
// time and memory. Here a byte is recorded once, when it goes from 0 to
// non-zero; the output is the same set with no duplicates.
var bitsetPool = sync.Pool{New: func() any { b := make([]byte, (1<<24)/8); return &b }}

func extractFixed(data []byte) []store.Trigram {
	if len(data) < 3 {
		return nil
	}
	bp := bitsetPool.Get().(*[]byte)
	seen := *bp
	dirty := make([]uint32, 0, 1024)
	for i := 0; i <= len(data)-3; i++ {
		b0, b1, b2 := data[i], data[i+1], data[i+2]
		if b0 >= 'A' && b0 <= 'Z' {
			b0 |= 0x20
		}
		if b1 >= 'A' && b1 <= 'Z' {
			b1 |= 0x20
		}
		if b2 >= 'A' && b2 <= 'Z' {
			b2 |= 0x20
		}
		t := uint32(b0)<<16 | uint32(b1)<<8 | uint32(b2)
		idx := t / 8
		bit := byte(1 << (t % 8))
		if s := seen[idx]; s&bit == 0 {
			if s == 0 {
				dirty = append(dirty, idx)
			}
			seen[idx] = s | bit
		}
	}
	out := make([]store.Trigram, 0, len(dirty)*2)
	for _, idx := range dirty {
		b := seen[idx]
		for b != 0 {
			pos := idx*8 + uint32(bits.TrailingZeros8(b))
			out = append(out, store.Trigram{byte(pos >> 16), byte(pos >> 8), byte(pos)})
			b &= b - 1
		}
		seen[idx] = 0
	}
	bitsetPool.Put(bp)
	return out
}
