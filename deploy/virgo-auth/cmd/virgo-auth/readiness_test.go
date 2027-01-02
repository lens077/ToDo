package main

import (
	"context"
	"database/sql"
	"fmt"
	"net/http"
	"net/http/httptest"
	"os"
	"os/exec"
	"regexp"
	"strconv"
	"strings"
	"testing"
	"time"

	"virgo-auth/internal/device"
)

type readinessFixture struct {
	device.Store
	check func(context.Context) error
}

func (f *readinessFixture) Ready(ctx context.Context) error {
	if f.check == nil {
		return nil
	}
	return f.check(ctx)
}

// Check the precise two-probe contract in both the source and the Helm render.
func probeContract(chart string) (string, string, error) {
	probe := func(name string) string {
		match := regexp.MustCompile("(?m)^\\s*" + name + ":\\s*\\n\\s*httpGet: \\{ path: ([^,]+), port: http \\}").FindStringSubmatch(chart)
		if len(match) != 2 {
			return ""
		}
		return match[1]
	}
	path, live := probe("readinessProbe"), probe("livenessProbe")
	if path != "/readyz" || live != "/healthz" {
		return "", "", fmt.Errorf("chart readiness=%s liveness=%s", path, live)
	}
	timeout := regexp.MustCompile("(?m)^\\s*readinessProbe:\\s*\\n[^\\n]+\\n\\s*timeoutSeconds: (\\d+)").FindStringSubmatch(chart)
	if len(timeout) != 2 {
		return "", "", fmt.Errorf("missing chart readiness timeout")
	}
	seconds, err := strconv.Atoi(timeout[1])
	if err != nil || seconds < 2 {
		return "", "", fmt.Errorf("chart timeout must exceed one-second dependency timeout: %v", timeout)
	}
	return path, live, nil
}

func TestRenderedProbeContract(t *testing.T) {
	if _, err := exec.LookPath("helm"); err != nil {
		if os.Getenv("CI") == "true" {
			t.Fatal("required Helm executable unavailable in PR CI")
		}
		t.Skip("Helm unavailable; source mapping and handler regression still run")
	}
	out, err := exec.Command("helm", "template", "pr-review", "../../chart/virgo-auth", "-f", "../../chart/virgo-auth/values-prod.yaml", "--show-only", "templates/auth.yaml").CombinedOutput()
	if err != nil {
		t.Fatalf("render auth Deployment: %v", err)
	}
	if _, _, err := probeContract(string(out)); err != nil {
		t.Fatal(err)
	}
}

func TestProbeDependencyState(t *testing.T) {
	chart, err := os.ReadFile("../../chart/virgo-auth/templates/auth.yaml")
	if err != nil {
		t.Fatal(err)
	}
	path, live, err := probeContract(string(chart))
	if err != nil {
		t.Fatal(err)
	}
	// Reject exactly the regressions that previously escaped syntax-only lint.
	for _, mutation := range [][2]string{{"path: /readyz", "path: /healthz"}, {"path: /healthz", "path: /readyz"}, {"timeoutSeconds: 2", "timeoutSeconds: 1"}} {
		bad := strings.Replace(string(chart), mutation[0], mutation[1], 1)
		if bad == string(chart) {
			t.Fatalf("mutation missing: %s", mutation[0])
		}
		if _, _, err := probeContract(bad); err == nil {
			t.Fatalf("accepted invalid probe mutation: %s", mutation[0])
		}
	}
	oldMux := http.DefaultServeMux
	http.DefaultServeMux = http.NewServeMux()
	t.Cleanup(func() { http.DefaultServeMux = oldMux })
	store := &readinessFixture{Store: device.NewMemory()}
	(&server{store: store}).install()
	check := func(path string, status int) {
		t.Helper()
		rec := httptest.NewRecorder()
		http.DefaultServeMux.ServeHTTP(rec, httptest.NewRequest(http.MethodGet, path, nil))
		if rec.Code != status {
			t.Fatalf("%s: expected %d; got %d", path, status, rec.Code)
		}
	}
	check(path, http.StatusOK)
	db, err := sql.Open("pgx", "postgres://fixture@127.0.0.1:1/fixture")
	if err != nil {
		t.Fatal(err)
	}
	if err := db.Close(); err != nil {
		t.Fatal(err)
	}
	store.check = db.PingContext
	check(live, http.StatusOK)
	check(path, http.StatusServiceUnavailable)
	store.check = nil
	check(path, http.StatusOK)
}

type slowReadinessFixture struct{ device.Store }

func (slowReadinessFixture) Ready(ctx context.Context) error {
	<-ctx.Done()
	return ctx.Err()
}

func TestReadinessTimeout(t *testing.T) {
	s := &server{store: slowReadinessFixture{}}
	rec := httptest.NewRecorder()
	start := time.Now()
	s.handleReady(rec, httptest.NewRequest(http.MethodGet, "/readyz", nil))
	if rec.Code != http.StatusServiceUnavailable || time.Since(start) > 2*time.Second {
		t.Fatalf("slow store: status=%d elapsed=%s", rec.Code, time.Since(start))
	}
	if strings.Contains(rec.Body.String(), "deadline") || rec.Header().Get("Cache-Control") != "no-store" {
		t.Fatalf("readiness leaked internal error or allowed caching: %s", rec.Body.String())
	}
}
