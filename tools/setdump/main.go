// Command setdump is the Go side of the structedit differential
// (rust/SPIKE-step4-set.md): it reads framed cases (a file name for
// FormatFor, the source, the path, the value, the flags), runs
// structedit.Set on each, and writes one framed result per case. The Rust
// side is `rnav __setdump` (RNAV_RS_NATIVE=__setdump); the two outputs must
// be byte-identical.
//
//	setdump <cases> <out>
//
// Framing: every field is a little-endian uint32 length and its bytes. A
// case is name, src, path, value, flags (one byte: 1 string, 2 delete,
// 4 create). A result is "O" start end text action old path (start and end
// as decimal fields), "E" message, or "P" (Set panicked).
package main

import (
	"bufio"
	"encoding/binary"
	"fmt"
	"io"
	"os"
	"strconv"

	"github.com/jordw/rnav/internal/structedit"
)

func field(r io.Reader) ([]byte, error) {
	var n uint32
	if err := binary.Read(r, binary.LittleEndian, &n); err != nil {
		return nil, err
	}
	b := make([]byte, n)
	_, err := io.ReadFull(r, b)
	return b, err
}

func put(w io.Writer, b []byte) {
	binary.Write(w, binary.LittleEndian, uint32(len(b)))
	w.Write(b)
}

func run(name string, src []byte, op structedit.Op) (out [][]byte) {
	defer func() {
		if recover() != nil {
			out = [][]byte{[]byte("P")}
		}
	}()
	r, err := structedit.Set(src, structedit.FormatFor(name, src), op)
	if err != nil {
		return [][]byte{[]byte("E"), []byte(err.Error())}
	}
	return [][]byte{[]byte("O"), []byte(strconv.Itoa(r.Start)), []byte(strconv.Itoa(r.End)),
		[]byte(r.Text), []byte(r.Action), []byte(r.Old), []byte(r.Path)}
}

func main() {
	if len(os.Args) != 3 {
		fmt.Fprintln(os.Stderr, "usage: setdump <cases> <out>")
		os.Exit(2)
	}
	in, err := os.Open(os.Args[1])
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
	f, err := os.Create(os.Args[2])
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
	r := bufio.NewReader(in)
	w := bufio.NewWriter(f)
	for {
		name, err := field(r)
		if err == io.EOF {
			break
		}
		if err != nil {
			fmt.Fprintln(os.Stderr, "setdump: bad input:", err)
			os.Exit(1)
		}
		src, _ := field(r)
		path, _ := field(r)
		value, _ := field(r)
		flags, err := field(r)
		if err != nil || len(flags) != 1 {
			fmt.Fprintln(os.Stderr, "setdump: bad input")
			os.Exit(1)
		}
		op := structedit.Op{Path: string(path), Value: string(value),
			String: flags[0]&1 != 0, Delete: flags[0]&2 != 0, Create: flags[0]&4 != 0}
		for _, b := range run(string(name), src, op) {
			put(w, b)
		}
	}
	if err := w.Flush(); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
	f.Close()
}
