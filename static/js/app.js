(function () {
  "use strict";

  function getCsrfToken() {
    var meta = document.querySelector('meta[name="csrf-token"]');
    return meta ? meta.getAttribute("content") : "";
  }

  // Automatically attach CSRF token to all HTMX requests
  document.addEventListener("htmx:configRequest", function (evt) {
    var token = getCsrfToken();
    if (token) {
      evt.detail.headers["X-CSRF-Token"] = token;
    }
  });

  // Copy-to-clipboard buttons (supports absolute text or dynamic origin-relative path)
  document.addEventListener("click", function (evt) {
    var btn = evt.target.closest("[data-copy-text], [data-copy-path]");
    if (!btn) return;
    var path = btn.getAttribute("data-copy-path");
    var text = path ? window.location.origin + path : btn.getAttribute("data-copy-text");
    if (!text) return;

    var original = btn.textContent;
    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(text).then(function () {
        btn.textContent = "Copied";
        setTimeout(function () {
          btn.textContent = original;
        }, 1600);
      });
    } else {
      var area = document.createElement("textarea");
      area.value = text;
      area.style.position = "fixed";
      area.style.opacity = "0";
      document.body.appendChild(area);
      area.select();
      try {
        document.execCommand("copy");
        btn.textContent = "Copied";
        setTimeout(function () {
          btn.textContent = original;
        }, 1600);
      } finally {
        document.body.removeChild(area);
      }
    }
  });

  // Live SSE Event Stream Manager with automatic exponential-backoff reconnect
  function initSseStream() {
    var statusEl = document.querySelector("[data-sse-status]");
    if (!statusEl || typeof EventSource === "undefined") return;

    var dot = statusEl.querySelector("[data-sse-dot]");
    var label = statusEl.querySelector("[data-sse-label]");

    function setState(connected, text) {
      if (dot) {
        dot.className = connected
          ? "h-2 w-2 rounded-full bg-teal-600"
          : "h-2 w-2 rounded-full bg-amber-500";
      }
      if (label) {
        label.textContent = text || (connected ? "Live stream connected" : "Reconnecting stream...");
      }
    }

    var source = null;
    var retryDelayMs = 1500;
    var reconnectTimer = null;
    var refreshTimer = null;

    function triggerRealtimeRefreshes(detail) {
      window.dispatchEvent(new CustomEvent("bsap:event", { detail: detail }));

      // Do not trigger full HTMX HTML swaps on high-frequency WebRTC/frame signaling messages
      if (
        detail &&
        (detail.event_type === "webrtc_signal" || detail.event_type === "camera_frame_ready")
      ) {
        return;
      }

      if (refreshTimer) clearTimeout(refreshTimer);
      refreshTimer = setTimeout(function () {
        if (!window.htmx) return;
        document.querySelectorAll("[data-refresh-on-sse]").forEach(function (el) {
          // Optional scoping: if element specifies data-sse-session or data-sse-campaign, filter cleanly
          var scopeSession = el.getAttribute("data-sse-session");
          var scopeCampaign = el.getAttribute("data-sse-campaign");
          if (detail && scopeSession && detail.session_id && detail.session_id !== scopeSession) {
            return;
          }
          if (detail && scopeCampaign && detail.campaign_id && detail.campaign_id !== scopeCampaign) {
            return;
          }
          window.htmx.trigger(el, "bsapRefresh");
        });
      }, 200);
    }

    function connect() {
      if (source) {
        try {
          source.close();
        } catch (_) {}
      }

      source = new EventSource("/events/stream");

      source.onopen = function () {
        retryDelayMs = 1500;
        setState(true, "Live stream connected");
      };

      source.addEventListener("assessment_event", function (evt) {
        retryDelayMs = 1500;
        setState(true, "Live stream connected");
        var parsed = null;
        try {
          parsed = JSON.parse(evt.data);
        } catch (_) {}
        triggerRealtimeRefreshes(parsed);
      });

      source.onerror = function () {
        setState(false, "Reconnecting stream...");
        try {
          source.close();
        } catch (_) {}
        if (reconnectTimer) clearTimeout(reconnectTimer);
        reconnectTimer = setTimeout(function () {
          retryDelayMs = Math.min(retryDelayMs * 2, 15000);
          connect();
        }, retryDelayMs);
      };
    }

    connect();

    // Refresh immediately when browser tab regains visibility after sleep
    document.addEventListener("visibilitychange", function () {
      if (document.visibilityState === "visible") {
        triggerRealtimeRefreshes(null);
      }
    });

    window.addEventListener("beforeunload", function () {
      if (source) {
        try {
          source.close();
        } catch (_) {}
      }
    });
  }

  // Mobile sidebar toggle
  function initSidebarToggle() {
    var btn = document.querySelector("[data-sidebar-toggle]");
    var nav = document.querySelector("[data-sidebar-nav]");
    if (!btn || !nav) return;
    btn.addEventListener("click", function () {
      nav.classList.toggle("hidden");
    });
  }

  // Campaign Delete Confirmation Modal (strict CSP compliant, zero inline JS)
  function initDeleteCampaignModal() {
    var modal = document.getElementById("delete-campaign-modal");
    if (!modal) return;

    var titleEl = modal.querySelector("[data-delete-name]");
    var impactEl = modal.querySelector("[data-delete-impact]");
    var formPermanent = modal.querySelector("[data-delete-form-permanent]");
    var formArchive = modal.querySelector("[data-delete-form-archive]");
    var confirmChk = modal.querySelector("[data-delete-confirm-checkbox]");
    var submitPermanent = modal.querySelector("[data-delete-submit-permanent]");

    function closeModal() {
      modal.classList.add("hidden");
      if (confirmChk) confirmChk.checked = false;
      if (submitPermanent) submitPermanent.disabled = true;
    }

    document.addEventListener("click", function (evt) {
      var trigger = evt.target.closest("[data-open-delete-campaign]");
      if (trigger) {
        var cid = trigger.getAttribute("data-campaign-id");
        var name = trigger.getAttribute("data-campaign-name") || "this campaign";
        var sessions = trigger.getAttribute("data-campaign-sessions") || "0";
        var completed = trigger.getAttribute("data-campaign-completed") || "0";
        if (titleEl) titleEl.textContent = name;
        if (impactEl) {
          impactEl.textContent =
            "Permanently deleting '" +
            name +
            "' will immediately erase " +
            sessions +
            " session(s) (" +
            completed +
            " completed) and all associated browser, geolocation, camera, and timeline records in a single transaction. This action is audited and cannot be undone.";
        }
        var actionUrl = "/campaigns/" + encodeURIComponent(cid) + "/delete";
        if (formPermanent) formPermanent.setAttribute("action", actionUrl);
        if (formArchive) formArchive.setAttribute("action", actionUrl);
        if (confirmChk) confirmChk.checked = false;
        if (submitPermanent) submitPermanent.disabled = true;
        modal.classList.remove("hidden");
        return;
      }

      if (evt.target.closest("[data-close-delete-modal]") || evt.target === modal) {
        closeModal();
      }
    });

    if (confirmChk && submitPermanent) {
      confirmChk.addEventListener("change", function () {
        submitPermanent.disabled = !confirmChk.checked;
      });
    }

    document.addEventListener("keydown", function (evt) {
      if (evt.key === "Escape" && !modal.classList.contains("hidden")) {
        closeModal();
      }
    });
  }

  document.addEventListener("DOMContentLoaded", function () {
    initSseStream();
    initSidebarToggle();
    initDeleteCampaignModal();
  });
})();
