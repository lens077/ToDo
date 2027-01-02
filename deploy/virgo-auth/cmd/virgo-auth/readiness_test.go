package main

import (
	"context"
	"errors"
	"net/http"
	"net/http/httptest"
	"os"
	"strings"
	"testing"
	"time"

	"virgo-auth/internal/device"
)

type readinessFixture struct {
	device.Store
	unavailable bool
}

func (f *readinessFixture) Ready(ctx context.Context) error {
	if f.unavailable {
		return errors.New("synthetic storage unavailable")
	}
	return nil
}

func TestProbeDependencyState(t *testing.T) {
	path := os.Getenv("VIRGO_TEST_READINESS_PATH")
	if path == "" {
		path = "/readyz"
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
	store.unavailable = true
	check("/healthz", http.StatusOK)
	check(path, http.StatusServiceUnavailable)
	store.unavailable = false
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
