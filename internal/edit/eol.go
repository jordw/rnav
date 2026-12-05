package edit

import "bytes"

// LineEnding is the line break a file predominantly uses: "\r\n" when CRLF
// breaks outnumber bare LFs, "\n" when it has any other line break, and ""
// for a file with none (one line, or empty) — nothing to conform to.
func LineEnding(data []byte) string {
	lf := bytes.Count(data, []byte("\n"))
	if lf == 0 {
		return ""
	}
	crlf := bytes.Count(data, []byte("\r\n"))
	if crlf > lf-crlf {
		return "\r\n"
	}
	return "\n"
}

// WithLineEnding rewrites the line breaks of text to eol, so text written
// with LF (a heredoc, a shell string) lands in a CRLF file as CRLF, and CRLF
// text from a Windows pipe lands in an LF file as LF. eol "" returns text
// unchanged. A lone '\r' is not a line break and is kept.
func WithLineEnding(text, eol string) string {
	if eol == "" || !bytes.Contains([]byte(text), []byte("\n")) {
		return text
	}
	b := bytes.ReplaceAll([]byte(text), []byte("\r\n"), []byte("\n"))
	if eol == "\r\n" {
		b = bytes.ReplaceAll(b, []byte("\n"), []byte("\r\n"))
	}
	return string(b)
}
