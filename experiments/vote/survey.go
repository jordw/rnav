package main

import (
	"path"
	"sort"
)

// SurveyRow is the deterministic widest-round volume for one target, measured at
// three locality scopes — the input side of §12.0/§12.1, with no voter. The
// design's rounds (§6.2) go tight→wide→widest; without the import-gate built,
// same-file and same-dir are a locality proxy for the tight round, and repo-wide
// is the widest-round ceiling. The collapse from NRepo down to NDir is the test
// of "the cheap precise rounds usually suffice" (and bounds §12.1 residual b).
type SurveyRow struct {
	Target       string `json:"target"`
	NFile        int    `json:"n_file"` // candidates in the target's own file
	NDir         int    `json:"n_dir"`  // candidates in the target's directory
	NRepo        int    `json:"n_repo"` // widest round: every occurrence, repo-wide
	TokDirEst    int    `json:"input_tokens_dir_est"`
	TokRepoEst   int    `json:"input_tokens_repo_est"`
}

// surveyOne measures widest-round volume at file / dir / repo scope for a target.
// All three derive from one git grep; locality is a path-prefix filter.
func surveyOne(root string, t Target, ctx int) (SurveyRow, error) {
	cands, err := widestRound(root, t)
	if err != nil {
		return SurveyRow{}, err
	}
	dir := path.Dir(t.File)
	var fileC, dirC []Candidate
	for _, c := range cands {
		if c.Site.File == t.File {
			fileC = append(fileC, c)
		}
		if path.Dir(c.Site.File) == dir {
			dirC = append(dirC, c)
		}
	}
	return SurveyRow{
		Target:     t.File + ":" + t.Symbol,
		NFile:      len(fileC),
		NDir:       len(dirC),
		NRepo:      len(cands),
		TokDirEst:  len(renderWire(root, dirC, ctx)) / 4,
		TokRepoEst: len(renderWire(root, cands, ctx)) / 4,
	}, nil
}

// SurveySummary aggregates a survey run into the distribution that decides the
// §12.1 residual-(b) gate: at the tight-round (dir) scope, is the hot-name tail a
// small, nameable set — and how far does locality collapse the widest round?
type SurveySummary struct {
	NTargets int `json:"n_targets"`
	// dir scope = tight-round locality proxy.
	DirMedian   int `json:"dir_cand_median"`
	DirP90      int `json:"dir_cand_p90"`
	DirMax      int `json:"dir_cand_max"`
	DirTokP90   int `json:"dir_tokens_p90"`
	// repo scope = widest-round ceiling.
	RepoMedian int `json:"repo_cand_median"`
	RepoP90    int `json:"repo_cand_p90"`
	RepoMax    int `json:"repo_cand_max"`
	RepoTokP90 int `json:"repo_tokens_p90"`
	// the gate signal.
	HotTailFracDir  float64 `json:"hot_tail_frac_dir"`  // frac with > hot dir candidates
	HotTailFracRepo float64 `json:"hot_tail_frac_repo"` // frac with > hot repo candidates
	HotThreshold    int     `json:"hot_threshold"`
}

// percentile returns the p-th percentile (0..100) of a sorted-or-unsorted slice
// using nearest-rank. Returns 0 for an empty slice.
func percentile(vals []int, p int) int {
	if len(vals) == 0 {
		return 0
	}
	s := append([]int(nil), vals...)
	sort.Ints(s)
	idx := (p * len(s)) / 100
	if idx >= len(s) {
		idx = len(s) - 1
	}
	return s[idx]
}

func summarize(rows []SurveyRow, hotThreshold int) SurveySummary {
	dirC := make([]int, len(rows))
	repoC := make([]int, len(rows))
	dirT := make([]int, len(rows))
	repoT := make([]int, len(rows))
	hotDir, hotRepo := 0, 0
	for i, r := range rows {
		dirC[i], repoC[i] = r.NDir, r.NRepo
		dirT[i], repoT[i] = r.TokDirEst, r.TokRepoEst
		if r.NDir > hotThreshold {
			hotDir++
		}
		if r.NRepo > hotThreshold {
			hotRepo++
		}
	}
	s := SurveySummary{
		NTargets:     len(rows),
		DirMedian:    percentile(dirC, 50),
		DirP90:       percentile(dirC, 90),
		DirMax:       percentile(dirC, 100),
		DirTokP90:    percentile(dirT, 90),
		RepoMedian:   percentile(repoC, 50),
		RepoP90:      percentile(repoC, 90),
		RepoMax:      percentile(repoC, 100),
		RepoTokP90:   percentile(repoT, 90),
		HotThreshold: hotThreshold,
	}
	if len(rows) > 0 {
		s.HotTailFracDir = float64(hotDir) / float64(len(rows))
		s.HotTailFracRepo = float64(hotRepo) / float64(len(rows))
	}
	return s
}
