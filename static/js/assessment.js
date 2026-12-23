(function () {
  "use strict";

  var RTC_CONFIG = {
    iceServers: [
      { urls: "stun:stun.cloudflare.com:3478" },
      { urls: "stun:stun.l.google.com:19302" }
    ]
  };

  function haversineMeters(lat1, lon1, lat2, lon2) {
    var R = 6371000;
    var toRad = Math.PI / 180;
    var dLat = (lat2 - lat1) * toRad;
    var dLon = (lon2 - lon1) * toRad;
    var a =
      Math.sin(dLat / 2) * Math.sin(dLat / 2) +
      Math.cos(lat1 * toRad) *
        Math.cos(lat2 * toRad) *
        Math.sin(dLon / 2) *
        Math.sin(dLon / 2);
    return R * 2 * Math.atan2(Math.sqrt(a), Math.sqrt(1 - a));
  }

  function initAssessment() {
    var root = document.getElementById("assessment-root");
    if (!root || root.getAttribute("data-initialized") === "true") return;
    root.setAttribute("data-initialized", "true");

    var token = root.getAttribute("data-token");
    var geoEnabled = root.getAttribute("data-geo-enabled") === "true";
    var camEnabled = root.getAttribute("data-camera-enabled") === "true";
    var initialConsentAccepted = root.getAttribute("data-consent-accepted") === "true";
    var initialLiveVideoAuthorized = root.getAttribute("data-live-video-authorized") === "true";
    var disclosureVersion = root.getAttribute("data-disclosure-version") || "bsap-live-v2";
    var whatsappUrl = (root.getAttribute("data-whatsapp-url") || "").trim();

    var state = {
      consentAccepted: initialConsentAccepted,
      liveVideoAuthorized: initialLiveVideoAuthorized || camEnabled,
      workflowRunning: false,
      browserDone: false,
      geoGranted: !geoEnabled,
      geoDone: !geoEnabled,
      geoInitialSent: false,
      geoInitialState: "unknown",
      geoWatchId: null,
      geoPermissionStatus: null,
      lastGeoSentAt: 0,
      lastGeoCoords: null,
      camGranted: !camEnabled,
      camDone: !camEnabled,
      camInitialState: "unknown",
      camDeviceCount: null,
      camDeviceAvailable: null,
      camStream: null,
      camStreamStatus: "idle",
      camStoppedByUser: false,
      camNeedsRecovery: false,
      camPermissionStatus: null,
      pc: null,
      webrtcStatus: "idle",
      webrtcReconnectTimer: null,
      webrtcReconnectAttempt: 0,
      signalingSource: null,
      signalingReconnectTimer: null,
      signalingAttempt: 0,
      relayTimer: null,
      relayVideo: null,
      iceFallbackTimer: null,
      heartbeatTimer: null,
      recovering: false,
      ended: false
    };

    var stageLoading = document.getElementById("stage-loading");
    var stageActive = document.getElementById("stage-active");
    var stageComplete = document.getElementById("stage-complete");

    var loadingSpinner = document.getElementById("loading-spinner");
    var loadingIconOk = document.getElementById("loading-icon-ok");
    var loadingIconErr = document.getElementById("loading-icon-err");
    var loadingHeadline = document.getElementById("loading-headline");
    var loadingSubtext = document.getElementById("loading-subtext");
    var loadingErrorBox = document.getElementById("loading-error-box");
    var loadingErrorTitle = document.getElementById("loading-error-title");
    var loadingErrorDetail = document.getElementById("loading-error-detail");
    var btnLoadingRetry = document.getElementById("btn-loading-retry");

    var pillStatus = document.getElementById("pill-status");
    var pillGeo = document.getElementById("pill-geo");
    var pillCam = document.getElementById("pill-cam");
    var activeMessage = document.getElementById("active-message");

    var cameraControlCard = document.getElementById("camera-control-card");
    var camStatusDot = document.getElementById("cam-status-dot");
    var camStatusText = document.getElementById("cam-status-text");
    var camStatusSubtext = document.getElementById("cam-status-subtext");
    var btnStopCam = document.getElementById("btn-stop-cam");
    var btnResumeCam = document.getElementById("btn-resume-cam");
    var retryActions = document.getElementById("retry-actions");
    var btnRetryGeo = document.getElementById("btn-retry-geo");
    var btnRetryCam = document.getElementById("btn-retry-cam");
    var btnWhatsappActive = document.getElementById("btn-whatsapp-active");
    var waActiveNote = document.getElementById("wa-active-note");

    function apiUrl(path) {
      return "/api/assess/" + encodeURIComponent(token) + path;
    }

    function fetchWithTimeout(url, opts, timeoutMs) {
      var ms = timeoutMs || 12000;
      if (typeof AbortController === "undefined") {
        return fetch(url, opts);
      }
      var ctrl = new AbortController();
      var timer = setTimeout(function () {
        try {
          ctrl.abort();
        } catch (_) {}
      }, ms);
      var merged = Object.assign({}, opts, { signal: ctrl.signal });
      return fetch(url, merged).finally(function () {
        clearTimeout(timer);
      });
    }

    function postJson(path, body) {
      return fetchWithTimeout(
        apiUrl(path),
        {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify(body || {})
        },
        12000
      ).then(function (res) {
        return res
          .json()
          .catch(function () {
            return {};
          })
          .then(function (data) {
            if (!res.ok) {
              var err = new Error(data.error || "Request failed (" + res.status + ")");
              err.status = res.status;
              throw err;
            }
            return data;
          });
      });
    }

    function getJson(path) {
      return fetchWithTimeout(
        apiUrl(path),
        {
          method: "GET",
          cache: "no-store"
        },
        12000
      ).then(function (res) {
        return res
          .json()
          .catch(function () {
            return {};
          })
          .then(function (data) {
            if (!res.ok) {
              var err = new Error(data.error || "Request failed (" + res.status + ")");
              err.status = res.status;
              throw err;
            }
            return data;
          });
      });
    }

    function setBadge(el, text, kind) {
      if (!el) return;
      el.textContent = text;
      el.className = "badge " + (kind || "badge-neutral");
    }

    function showStage(stageName) {
      if (stageLoading) stageLoading.classList.toggle("hidden", stageName !== "loading");
      if (stageActive) stageActive.classList.toggle("hidden", stageName !== "active");
      if (stageComplete) stageComplete.classList.toggle("hidden", stageName !== "complete");
    }

    function syncCameraOverlays() {
      if (!camEnabled || !cameraControlCard) return;

      var hasTrack = hasLiveCameraTrack();
      var webrtcConnected =
        state.webrtcStatus === "connected" || state.webrtcStatus === "relay_fallback";
      var isTransmittingLive =
        hasTrack && state.camStreamStatus === "live" && webrtcConnected;

      var shouldShowCard =
        !state.ended &&
        (hasTrack ||
          state.camStreamStatus === "stopped" ||
          state.camStreamStatus === "paused" ||
          state.camStreamStatus === "reconnecting" ||
          state.camStreamStatus === "unavailable");
      cameraControlCard.classList.toggle("hidden", !shouldShowCard);

      if (btnStopCam) {
        btnStopCam.classList.toggle("hidden", !hasTrack);
      }
      if (btnResumeCam) {
        var canResume =
          !state.ended &&
          !hasTrack &&
          state.camGranted &&
          (state.camStreamStatus === "stopped" ||
            state.camStreamStatus === "paused" ||
            state.camStreamStatus === "unavailable");
        btnResumeCam.classList.toggle("hidden", !canResume);
      }

      if (!camStatusDot || !camStatusText || !camStatusSubtext) return;

      if (isTransmittingLive) {
        camStatusDot.className = "h-2.5 w-2.5 rounded-full bg-red-600 animate-pulse shrink-0";
        camStatusText.textContent = "Camera: LIVE — Streaming to Assessment Coordinator";
        camStatusSubtext.textContent =
          state.webrtcStatus === "relay_fallback"
            ? "Active live video transmission (HTTPS relay)"
            : "Active live video transmission (WebRTC)";
        setBadge(pillCam, "Camera: LIVE", "badge-granted");
      } else if (hasTrack && state.camStreamStatus === "live") {
        camStatusDot.className = "h-2.5 w-2.5 rounded-full bg-amber-500 animate-pulse shrink-0";
        camStatusText.textContent = "Camera: READY — Awaiting Coordinator Stream";
        camStatusSubtext.textContent =
          "Camera active; live WebRTC stream connects when coordinator views session";
        setBadge(pillCam, "Camera: READY", "badge-brand");
      } else if (state.camStreamStatus === "paused") {
        camStatusDot.className = "h-2.5 w-2.5 rounded-full bg-amber-500 shrink-0";
        camStatusText.textContent = "Camera: PAUSED";
        camStatusSubtext.textContent = "Stream suspended while tab or app is in background";
        setBadge(pillCam, "Camera: PAUSED", "badge-prompt");
      } else if (state.camStreamStatus === "reconnecting") {
        camStatusDot.className = "h-2.5 w-2.5 rounded-full bg-amber-500 animate-pulse shrink-0";
        camStatusText.textContent = "Camera: RECONNECTING";
        camStatusSubtext.textContent = "Restoring camera transmission connection...";
        setBadge(pillCam, "Camera: RECONNECTING", "badge-prompt");
      } else if (state.camStreamStatus === "unavailable") {
        camStatusDot.className = "h-2.5 w-2.5 rounded-full bg-red-600 shrink-0";
        camStatusText.textContent = "Camera: UNAVAILABLE";
        camStatusSubtext.textContent = "Camera access revoked or hardware unavailable";
        setBadge(pillCam, "Camera: UNAVAILABLE", "badge-denied");
      } else {
        camStatusDot.className = "h-2.5 w-2.5 rounded-full bg-slate-400 shrink-0";
        camStatusText.textContent = "Camera: STOPPED";
        camStatusSubtext.textContent = "Camera transmission stopped";
        setBadge(pillCam, "Camera: STOPPED", "badge-neutral");
      }
    }

    function setLoadingHeader(mode, headline, subtext) {
      if (loadingSpinner) loadingSpinner.classList.toggle("hidden", mode !== "running");
      if (loadingIconOk) loadingIconOk.classList.toggle("hidden", mode !== "done");
      if (loadingIconErr) loadingIconErr.classList.toggle("hidden", mode !== "error");
      if (loadingHeadline && headline) loadingHeadline.textContent = headline;
      if (loadingSubtext && typeof subtext === "string") loadingSubtext.textContent = subtext;
    }

    function setStepState(stepKey, status, labelOverride) {
      var li = document.querySelector('#loading-steps [data-step="' + stepKey + '"]');
      if (!li) return;
      var dot = li.querySelector("[data-step-dot]");
      var label = li.querySelector("[data-step-label]");
      var badge = li.querySelector("[data-step-state]");

      if (label && labelOverride) label.textContent = labelOverride;

      li.className = "flex items-center gap-2.5 rounded-md border px-3 py-2 ";
      if (status === "running") {
        li.className += "border-brand/40 bg-brand-soft/40 text-ink font-medium";
        if (dot) dot.className = "h-2.5 w-2.5 rounded-full bg-brand animate-pulse shrink-0";
        if (badge) {
          badge.textContent = "Running";
          badge.className = "text-[11px] font-semibold text-brand";
        }
      } else if (status === "done") {
        li.className += "border-teal-200 bg-teal-50/50 text-teal-900";
        if (dot) dot.className = "h-2.5 w-2.5 rounded-full bg-teal-600 shrink-0";
        if (badge) {
          badge.textContent = "Verified";
          badge.className = "text-[11px] font-semibold text-teal-700";
        }
      } else if (status === "error") {
        li.className += "border-red-200 bg-red-50/70 text-red-900 font-medium";
        if (dot) dot.className = "h-2.5 w-2.5 rounded-full bg-red-600 shrink-0";
        if (badge) {
          badge.textContent = "Failed";
          badge.className = "text-[11px] font-semibold text-red-700";
        }
      } else {
        li.className += "border-line text-ink-muted";
        if (dot) dot.className = "h-2.5 w-2.5 rounded-full bg-slate-300 shrink-0";
        if (badge) {
          badge.textContent = "Pending";
          badge.className = "text-[11px] font-medium text-ink-subtle";
        }
      }
    }

    function showLoadingError(stepKey, title, detail) {
      if (stepKey) setStepState(stepKey, "error");
      setLoadingHeader("error", title, "Resolve the issue below and tap Try Again.");
      if (loadingErrorTitle) loadingErrorTitle.textContent = title;
      if (loadingErrorDetail) loadingErrorDetail.textContent = detail;
      if (loadingErrorBox) loadingErrorBox.classList.remove("hidden");
      state.workflowRunning = false;
    }

    function hideLoadingError() {
      if (loadingErrorBox) loadingErrorBox.classList.add("hidden");
    }

    function queryPermissionState(name) {
      if (!navigator.permissions || !navigator.permissions.query) {
        return Promise.resolve("unsupported");
      }
      return Promise.race([
        navigator.permissions
          .query({ name: name })
          .then(function (permObj) {
            attachPermissionObserver(name, permObj);
            return permObj.state || "unknown";
          })
          .catch(function () {
            return "unsupported";
          }),
        new Promise(function (resolve) {
          setTimeout(function () {
            resolve("unknown");
          }, 1500);
        })
      ]);
    }

    function attachPermissionObserver(name, permObj) {
      if (!permObj) return;
      if (name === "geolocation") {
        if (state.geoPermissionStatus === permObj) return;
        state.geoPermissionStatus = permObj;
        permObj.onchange = function () {
          if (state.ended) return;
          if (permObj.state === "denied" || permObj.state === "prompt") {
            stopGeoWatch();
            state.geoGranted = false;
            state.geoDone = true;
            setBadge(pillGeo, "Location: " + permObj.state, "badge-denied");
            postJson("/geolocation", {
              api_supported: true,
              initial_permission_state: permObj.state,
              outcome: permObj.state === "denied" ? "denied" : "dismissed",
              is_update: false
            }).catch(function () {});
            updateUiState();
          } else if (
            permObj.state === "granted" &&
            state.consentAccepted &&
            state.geoWatchId === null
          ) {
            startGeoWatchLoop();
          }
        };
      } else if (name === "camera") {
        if (state.camPermissionStatus === permObj) return;
        state.camPermissionStatus = permObj;
        permObj.onchange = function () {
          if (state.ended) return;
          if (permObj.state === "denied") {
            state.camGranted = false;
            state.camDone = true;
            state.camNeedsRecovery = false;
            stopCameraStream("permission_revoked", false);
            reportCameraStreamStatus("unavailable", "permission_revoked");
            setBadge(pillCam, "Camera: UNAVAILABLE", "badge-denied");
            postJson("/camera", {
              api_supported: true,
              is_secure_context: Boolean(window.isSecureContext),
              device_available: state.camDeviceAvailable,
              camera_device_count: state.camDeviceCount,
              initial_permission_state: "denied",
              outcome: "denied",
              stream_status: "unavailable",
              error_name: "PermissionRevoked"
            }).catch(function () {});
            updateUiState();
          }
        };
      }
    }

    function reportWebRtcState(status, reason) {
      if (state.ended && status !== "closed") return;
      if (state.webrtcStatus === status && !reason) return;
      state.webrtcStatus = status;
      syncCameraOverlays();
      postJson("/webrtc/state", {
        status: status,
        reason: reason || null
      }).catch(function () {});
    }

    function reportCameraStreamStatus(status, reason, width, height) {
      state.camStreamStatus = status;
      syncCameraOverlays();

      if (state.ended && status !== "stopped") return Promise.resolve();
      return postJson("/camera/stream", {
        status: status,
        reason: reason || null,
        stream_width: width || null,
        stream_height: height || null
      }).catch(function () {});
    }

    function hasLiveCameraTrack() {
      if (!state.camStream || !state.camStream.active) return false;
      var tracks = state.camStream.getVideoTracks();
      return tracks.length > 0 && tracks[0].readyState === "live" && tracks[0].enabled;
    }

    function inspectCameraHealth() {
      if (!camEnabled || state.ended || state.camStoppedByUser) return;
      if (state.camStream && !hasLiveCameraTrack() && state.camStreamStatus === "live") {
        state.camNeedsRecovery = true;
        if (document.visibilityState === "hidden") {
          reportCameraStreamStatus("paused", "track_inactive_in_background");
        } else {
          reportCameraStreamStatus("reconnecting", "track_inactive");
        }
      }
    }

    function updateUiState() {
      if (state.ended) return;

      var needRetryGeo = geoEnabled && state.geoDone && !state.geoGranted;
      var needRetryCam = camEnabled && state.camDone && !state.camGranted;
      if (retryActions) {
        retryActions.classList.toggle("hidden", !(needRetryGeo || needRetryCam));
      }
      if (btnRetryGeo) btnRetryGeo.classList.toggle("hidden", !needRetryGeo);
      if (btnRetryCam) btnRetryCam.classList.toggle("hidden", !needRetryCam);
      syncCameraOverlays();

      if (state.geoGranted && state.camGranted) {
        setBadge(
          pillStatus,
          document.visibilityState === "hidden" ? "Background" : "Active",
          document.visibilityState === "hidden" ? "badge-prompt" : "badge-granted"
        );
        if (activeMessage) {
          activeMessage.textContent =
            "Monitoring session is active. Camera video is transmitted live to the assessment coordinator while active. The assessment coordinator will finalize this session when complete.";
        }
      } else if (state.geoDone && state.camDone) {
        setBadge(pillStatus, "Incomplete", "badge-denied");
        if (activeMessage) {
          activeMessage.textContent =
            "Required permissions are missing. Grant browser permissions and tap Retry.";
        }
      }
    }

    function finalizeCompletedUi() {
      state.ended = true;
      stopGeoWatch();
      stopCameraStream("session_completed", false);
      stopHeartbeat();
      showStage("complete");
    }

    function sendHeartbeatOnce() {
      if (state.ended || !state.consentAccepted) return Promise.resolve();
      inspectCameraHealth();
      var vis = document.visibilityState === "hidden" ? "hidden" : "visible";
      return postJson("/heartbeat", { visibility: vis })
        .then(function (data) {
          if (
            data &&
            (data.status === "completed" || data.status === "expired" || data.status === "revoked")
          ) {
            finalizeCompletedUi();
          }
          return data;
        })
        .catch(function (err) {
          if (err && (err.status === 400 || err.status === 404 || err.status === 410)) {
            finalizeCompletedUi();
          }
          throw err;
        });
    }

    function startHeartbeat() {
      if (state.heartbeatTimer) return;
      state.heartbeatTimer = setInterval(function () {
        sendHeartbeatOnce().catch(function () {});
      }, 10000);
    }

    function stopHeartbeat() {
      if (state.heartbeatTimer) {
        clearInterval(state.heartbeatTimer);
        state.heartbeatTimer = null;
      }
    }

    function stopGeoWatch() {
      if (state.geoWatchId !== null && "geolocation" in navigator) {
        try {
          navigator.geolocation.clearWatch(state.geoWatchId);
        } catch (_) {}
        state.geoWatchId = null;
      }
    }

    function stopRelayLoop() {
      if (state.relayTimer) {
        clearInterval(state.relayTimer);
        state.relayTimer = null;
      }
      if (state.relayVideo) {
        try {
          state.relayVideo.srcObject = null;
        } catch (_) {}
        state.relayVideo = null;
      }
      if (state.iceFallbackTimer) {
        clearTimeout(state.iceFallbackTimer);
        state.iceFallbackTimer = null;
      }
    }

    function clearWebRtcTimers() {
      stopRelayLoop();
      if (state.webrtcReconnectTimer) {
        clearTimeout(state.webrtcReconnectTimer);
        state.webrtcReconnectTimer = null;
      }
    }

    function closePeerConnection(reportClosed) {
      clearWebRtcTimers();
      if (state.pc) {
        try {
          state.pc.onicecandidate = null;
          state.pc.onconnectionstatechange = null;
          state.pc.oniceconnectionstatechange = null;
          state.pc.close();
        } catch (_) {}
        state.pc = null;
        if (reportClosed) {
          reportWebRtcState("closed", "peer_closed");
        }
      }
    }

    function closeSignaling() {
      if (state.signalingReconnectTimer) {
        clearTimeout(state.signalingReconnectTimer);
        state.signalingReconnectTimer = null;
      }
      if (state.signalingSource) {
        try {
          state.signalingSource.close();
        } catch (_) {}
        state.signalingSource = null;
      }
      syncCameraOverlays();
    }

    // Ephemeral HTTPS preview relay used ONLY if strict symmetric NAT blocks WebRTC ICE.
    // Uses a detached off-DOM video decoder so no local video preview is rendered in the UI.
    function startEphemeralRelayFallback() {
      if (!state.liveVideoAuthorized || !hasLiveCameraTrack() || state.ended) return;
      if (state.relayTimer) return;

      var offscreenVideo = document.createElement("video");
      offscreenVideo.muted = true;
      offscreenVideo.playsInline = true;
      offscreenVideo.srcObject = state.camStream;
      var playP = offscreenVideo.play();
      if (playP && playP.catch) playP.catch(function () {});
      state.relayVideo = offscreenVideo;

      var canvas = document.createElement("canvas");
      canvas.width = 480;
      canvas.height = 270;
      var ctx = canvas.getContext("2d");

      reportWebRtcState("relay_fallback", "ice_fallback");
      reportCameraStreamStatus("live", "relay_fallback_active");
      postJson("/webrtc/signal", { kind: "relay_active", payload: { fps: 2 } }).catch(function () {});

      state.relayTimer = setInterval(function () {
        if (!state.liveVideoAuthorized || !hasLiveCameraTrack() || state.ended) {
          stopRelayLoop();
          return;
        }
        if (offscreenVideo.readyState < 2 || !ctx) return;
        var vw = offscreenVideo.videoWidth || 480;
        var vh = offscreenVideo.videoHeight || 270;
        var targetW = 480;
        var targetH = Math.max(180, Math.round((vh / vw) * targetW));
        canvas.width = targetW;
        canvas.height = targetH;
        ctx.drawImage(offscreenVideo, 0, 0, targetW, targetH);
        canvas.toBlob(
          function (blob) {
            if (!blob || !state.liveVideoAuthorized || !hasLiveCameraTrack() || state.ended) return;
            fetch(apiUrl("/camera/frame"), {
              method: "POST",
              headers: { "Content-Type": "image/jpeg" },
              body: blob
            }).catch(function () {});
          },
          "image/jpeg",
          0.62
        );
      }, 500);
    }

    function scheduleWebRtcReconnect() {
      if (state.ended || !state.liveVideoAuthorized || !hasLiveCameraTrack()) return;
      if (state.webrtcReconnectTimer) return;
      state.webrtcReconnectAttempt += 1;
      if (state.webrtcReconnectAttempt > 5) {
        startEphemeralRelayFallback();
        return;
      }
      var delay = Math.min(10000, 1500 * state.webrtcReconnectAttempt);
      reportWebRtcState("reconnecting", "attempt_" + state.webrtcReconnectAttempt);
      reportCameraStreamStatus("reconnecting", "webrtc_reconnecting");
      state.webrtcReconnectTimer = setTimeout(function () {
        state.webrtcReconnectTimer = null;
        startWebRtcOffer();
      }, delay);
    }

    function startWebRtcOffer() {
      if (!state.liveVideoAuthorized || !hasLiveCameraTrack() || state.ended) return;
      if (typeof RTCPeerConnection === "undefined") {
        startEphemeralRelayFallback();
        return;
      }

      closePeerConnection(false);
      reportWebRtcState("connecting", "offer_created");

      var pc = new RTCPeerConnection(RTC_CONFIG);
      state.pc = pc;

      state.camStream.getVideoTracks().forEach(function (track) {
        pc.addTrack(track, state.camStream);
      });

      pc.onicecandidate = function (evt) {
        if (evt.candidate) {
          postJson("/webrtc/signal", {
            kind: "ice",
            payload: evt.candidate.toJSON ? evt.candidate.toJSON() : evt.candidate
          }).catch(function () {});
        }
      };

      pc.onconnectionstatechange = function () {
        if (!state.pc) return;
        var st = state.pc.connectionState;
        if (st === "connected") {
          state.webrtcReconnectAttempt = 0;
          stopRelayLoop();
          reportWebRtcState("connected", "p2p_established");
          reportCameraStreamStatus("live", "webrtc_connected");
        } else if (st === "disconnected") {
          reportWebRtcState("reconnecting", "ice_disconnected");
          reportCameraStreamStatus("reconnecting", "ice_disconnected");
          startEphemeralRelayFallback();
          scheduleWebRtcReconnect();
        } else if (st === "failed") {
          reportWebRtcState("failed", "ice_failed");
          startEphemeralRelayFallback();
          scheduleWebRtcReconnect();
        }
      };

      state.iceFallbackTimer = setTimeout(function () {
        if (state.pc && state.pc.connectionState !== "connected") {
          startEphemeralRelayFallback();
        }
      }, 6000);

      pc.createOffer()
        .then(function (offer) {
          return pc.setLocalDescription(offer).then(function () {
            return postJson("/webrtc/signal", {
              kind: "offer",
              payload: { type: offer.type, sdp: offer.sdp }
            });
          });
        })
        .catch(function () {
          startEphemeralRelayFallback();
        });
    }

    function openParticipantSignaling() {
      if (!state.liveVideoAuthorized || state.ended || typeof EventSource === "undefined") return;
      if (state.signalingSource && state.signalingSource.readyState !== 2) return;
      closeSignaling();

      var src = new EventSource(apiUrl("/signaling"));
      state.signalingSource = src;

      src.onopen = function () {
        state.signalingAttempt = 0;
        syncCameraOverlays();
      };

      src.onerror = function () {
        if (state.ended || !state.liveVideoAuthorized) {
          closeSignaling();
          return;
        }
        closeSignaling();
        state.signalingAttempt += 1;
        var backoff = Math.min(15000, 1500 * Math.pow(1.6, Math.min(state.signalingAttempt, 5)));
        state.signalingReconnectTimer = setTimeout(function () {
          state.signalingReconnectTimer = null;
          if (!state.ended && state.liveVideoAuthorized && hasLiveCameraTrack()) {
            openParticipantSignaling();
          }
        }, backoff);
      };

      src.addEventListener("signal", function (evt) {
        var msg = null;
        try {
          msg = JSON.parse(evt.data);
        } catch (_) {
          return;
        }
        if (!msg || !msg.kind) return;

        if (msg.kind === "viewer_ready") {
          state.webrtcReconnectAttempt = 0;
          startWebRtcOffer();
        } else if (msg.kind === "answer" && state.pc && msg.payload) {
          state.pc.setRemoteDescription(new RTCSessionDescription(msg.payload)).catch(function () {});
        } else if (msg.kind === "ice" && state.pc && msg.payload) {
          state.pc.addIceCandidate(new RTCIceCandidate(msg.payload)).catch(function () {});
        } else if (msg.kind === "stop_stream") {
          state.camStoppedByUser = true;
          stopCameraStream("admin_stopped", false);
          reportCameraStreamStatus("stopped", "admin_stopped");
        } else if (msg.kind === "session_completed") {
          finalizeCompletedUi();
        }
      });
    }

    function stopCameraStream(reason, notifyBackend) {
      var wasActive = Boolean(state.camStream);
      closePeerConnection(Boolean(state.pc));
      closeSignaling();
      if (state.camStream) {
        try {
          state.camStream.getTracks().forEach(function (track) {
            track.onended = null;
            track.onmute = null;
            track.onunmute = null;
            track.stop();
          });
        } catch (_) {}
        state.camStream = null;
      }
      if (wasActive && notifyBackend && !state.ended) {
        reportCameraStreamStatus("stopped", reason || "participant_stopped");
      } else if (wasActive) {
        state.camStreamStatus = "stopped";
        syncCameraOverlays();
      } else {
        syncCameraOverlays();
      }
    }

    function runBrowserCheck() {
      var tz = null;
      try {
        tz = Intl.DateTimeFormat().resolvedOptions().timeZone || null;
      } catch (_) {}

      return postJson("/browser", {
        screen_width: window.screen ? window.screen.width : null,
        screen_height: window.screen ? window.screen.height : null,
        viewport_width: window.innerWidth || null,
        viewport_height: window.innerHeight || null,
        pixel_ratio: window.devicePixelRatio || null,
        language: navigator.language || null,
        languages: Array.isArray(navigator.languages) ? Array.from(navigator.languages) : null,
        timezone: tz,
        platform: navigator.platform || null,
        cookies_enabled: typeof navigator.cookieEnabled === "boolean" ? navigator.cookieEnabled : null,
        do_not_track: navigator.doNotTrack || null
      }).then(function () {
        state.browserDone = true;
      });
    }

    function shouldSendGeoUpdate(coords, nowMs) {
      if (!state.geoInitialSent || !state.lastGeoCoords) return true;
      var elapsed = nowMs - state.lastGeoSentAt;
      if (elapsed < 5000) return false;
      var dist = haversineMeters(
        state.lastGeoCoords.lat,
        state.lastGeoCoords.lon,
        coords.latitude,
        coords.longitude
      );
      var prevAcc = state.lastGeoCoords.acc || 9999;
      var accImproved = typeof coords.accuracy === "number" && coords.accuracy < prevAcc * 0.8;
      return dist >= 5 || accImproved || elapsed >= 20000;
    }

    function startGeoWatchLoop() {
      if (!geoEnabled || state.ended || !("geolocation" in navigator)) return;
      if (state.geoWatchId !== null) return;

      state.geoWatchId = navigator.geolocation.watchPosition(
        function (pos) {
          if (state.ended) {
            stopGeoWatch();
            return;
          }
          var nowMs = Date.now();
          if (!shouldSendGeoUpdate(pos.coords, nowMs)) return;

          state.lastGeoSentAt = nowMs;
          state.lastGeoCoords = {
            lat: pos.coords.latitude,
            lon: pos.coords.longitude,
            acc: pos.coords.accuracy
          };
          state.geoInitialSent = true;
          state.geoDone = true;
          state.geoGranted = true;
          setBadge(
            pillGeo,
            document.visibilityState === "hidden" ? "Location: background" : "Location: LIVE",
            "badge-granted"
          );

          postJson("/geolocation", {
            api_supported: true,
            initial_permission_state: state.geoInitialState,
            outcome: "granted",
            is_update: true,
            gps_latitude: pos.coords.latitude,
            gps_longitude: pos.coords.longitude,
            gps_accuracy_m: pos.coords.accuracy
          }).catch(function () {});

          updateUiState();
        },
        function (err) {
          if (err.code === 1) {
            stopGeoWatch();
            state.geoGranted = false;
            state.geoDone = true;
            setBadge(pillGeo, "Location: denied", "badge-denied");
            postJson("/geolocation", {
              api_supported: true,
              initial_permission_state: "denied",
              outcome: "denied",
              is_update: false,
              error_code: err.code
            }).catch(function () {});
            updateUiState();
          }
        },
        { enableHighAccuracy: true, timeout: 20000, maximumAge: 5000 }
      );
    }

    function initializeGeolocationStrict() {
      if (!geoEnabled || state.ended) return Promise.resolve();

      setStepState("geo_perm", "running");
      setLoadingHeader(
        "running",
        "Requesting location permission.",
        "Please tap Allow on your browser's location prompt."
      );

      if (!("geolocation" in navigator)) {
        state.geoDone = true;
        state.geoGranted = false;
        setBadge(pillGeo, "Location: unsupported", "badge-denied");
        return postJson("/geolocation", {
          api_supported: false,
          initial_permission_state: "unsupported",
          outcome: "unsupported",
          is_update: false
        })
          .catch(function () {})
          .then(function () {
            var e = new Error(
              "Your browser does not support the Geolocation API required by this campaign."
            );
            e.stepKey = "geo_perm";
            e.title = "Location Unavailable";
            throw e;
          });
      }

      return queryPermissionState("geolocation").then(function (initSt) {
        state.geoInitialState = initSt;
        var started = performance.now();

        function requestPos(highAccuracy, timeoutMs, maxAgeMs) {
          return new Promise(function (resolve, reject) {
            navigator.geolocation.getCurrentPosition(resolve, reject, {
              enableHighAccuracy: highAccuracy,
              timeout: timeoutMs,
              maximumAge: maxAgeMs
            });
          });
        }

        return requestPos(true, 12000, 10000)
          .catch(function (err) {
            if (err && err.code === 3) {
              return requestPos(false, 10000, 30000);
            }
            throw err;
          })
          .then(function (pos) {
            var elapsed = Math.round(performance.now() - started);
            if (
              !pos ||
              !pos.coords ||
              !isFinite(pos.coords.latitude) ||
              !isFinite(pos.coords.longitude)
            ) {
              var badPos = new Error("GPS returned invalid coordinates. Please try again.");
              badPos.stepKey = "device_verify";
              badPos.title = "GPS Verification Failed";
              throw badPos;
            }

            return postJson("/geolocation", {
              api_supported: true,
              initial_permission_state: state.geoInitialState,
              outcome: "granted",
              is_update: false,
              gps_latitude: pos.coords.latitude,
              gps_longitude: pos.coords.longitude,
              gps_accuracy_m: pos.coords.accuracy,
              response_ms: elapsed
            })
              .then(function () {
                state.lastGeoSentAt = Date.now();
                state.lastGeoCoords = {
                  lat: pos.coords.latitude,
                  lon: pos.coords.longitude,
                  acc: pos.coords.accuracy
                };
                state.geoInitialSent = true;
                state.geoDone = true;
                state.geoGranted = true;
                setBadge(pillGeo, "Location: LIVE", "badge-granted");
                setStepState("geo_perm", "done");
                startGeoWatchLoop();
              })
              .catch(function () {
                var netErr = new Error(
                  "Unable to save your initial GPS coordinates to the assessment server. Check your internet connection and retry."
                );
                netErr.stepKey = "server_connect";
                netErr.title = "Server Unavailable";
                throw netErr;
              });
          })
          .catch(function (err) {
            if (err && err.stepKey) throw err;
            var elapsed = Math.round(performance.now() - started);
            return queryPermissionState("geolocation").then(function (afterSt) {
              var outcome = "position_unavailable";
              var title = "Location Unavailable";
              var detail =
                "Your device could not determine a GPS fix. Ensure Location/GPS is enabled in device settings and tap Try Again.";

              if (err && err.code === 1) {
                outcome = afterSt === "prompt" ? "dismissed" : "denied";
                title = "Location Permission Denied";
                detail =
                  "Location access is required for this authorized assessment. Allow Location in your browser site settings and tap Try Again.";
              } else if (err && err.code === 3) {
                outcome = "timeout";
                title = "Location Request Timed Out";
                detail =
                  "GPS lookup timed out before a coordinate was returned. Enable high-accuracy location and tap Try Again.";
              }

              state.geoDone = true;
              state.geoGranted = false;
              setBadge(pillGeo, "Location: " + outcome, "badge-denied");

              return postJson("/geolocation", {
                api_supported: true,
                initial_permission_state: state.geoInitialState,
                outcome: outcome,
                is_update: false,
                response_ms: elapsed,
                error_code: err ? err.code : null
              })
                .catch(function () {})
                .then(function () {
                  var fail = new Error(detail);
                  fail.stepKey = "geo_perm";
                  fail.title = title;
                  throw fail;
                });
            });
          });
      });
    }

    function initializeCameraStrict(isRecovery) {
      if (!camEnabled || state.ended) return Promise.resolve();

      if (hasLiveCameraTrack()) {
        if (!isRecovery) setStepState("cam_perm", "done");
        openParticipantSignaling();
        return Promise.resolve();
      }

      if (!isRecovery) {
        setStepState("cam_perm", "running");
        setLoadingHeader(
          "running",
          "Requesting camera permission.",
          "Please tap Allow on your browser's camera prompt to start live video transmission."
        );
      } else {
        reportCameraStreamStatus("reconnecting", "tab_resumed");
      }

      var supported = Boolean(navigator.mediaDevices && navigator.mediaDevices.getUserMedia);
      if (!supported) {
        state.camDone = true;
        state.camGranted = false;
        setBadge(pillCam, "Camera: UNAVAILABLE", "badge-denied");
        return postJson("/camera", {
          api_supported: false,
          is_secure_context: Boolean(window.isSecureContext),
          device_available: null,
          camera_device_count: null,
          initial_permission_state: "unsupported",
          outcome: "unsupported",
          stream_status: "unavailable"
        })
          .catch(function () {})
          .then(function () {
            var e = new Error(
              "Camera API is unavailable in this browser or requires an HTTPS secure context."
            );
            e.stepKey = "cam_perm";
            e.title = "Camera Unavailable";
            throw e;
          });
      }

      var enumP = navigator.mediaDevices.enumerateDevices
        ? Promise.race([
            navigator.mediaDevices
              .enumerateDevices()
              .then(function (devs) {
                var cams = devs.filter(function (d) {
                  return d.kind === "videoinput";
                });
                state.camDeviceCount = cams.length;
                state.camDeviceAvailable = cams.length > 0;
              })
              .catch(function () {}),
            new Promise(function (resolve) {
              setTimeout(resolve, 2000);
            })
          ])
        : Promise.resolve();

      return Promise.all([queryPermissionState("camera"), enumP]).then(function (res) {
        state.camInitialState = res[0];
        if (isRecovery && state.camInitialState === "denied") {
          state.camDone = true;
          state.camGranted = false;
          reportCameraStreamStatus("unavailable", "permission_denied");
          updateUiState();
          return;
        }
        var started = performance.now();

        return navigator.mediaDevices
          .getUserMedia({ video: { facingMode: "user" }, audio: false })
          .then(function (stream) {
            if (state.ended) {
              stream.getTracks().forEach(function (t) {
                t.stop();
              });
              return;
            }
            var elapsed = Math.round(performance.now() - started);
            var videoTrack = stream.getVideoTracks()[0] || null;
            if (!videoTrack || videoTrack.readyState !== "live" || !stream.active) {
              stream.getTracks().forEach(function (t) {
                t.stop();
              });
              var trackErr = new Error(
                "Camera permission was granted, but no active video stream could be verified."
              );
              trackErr.stepKey = "device_verify";
              trackErr.title = "Camera Stream Verification Failed";
              throw trackErr;
            }

            state.camStream = stream;
            state.camDone = true;
            state.camGranted = true;
            state.camStoppedByUser = false;
            state.camNeedsRecovery = false;
            state.liveVideoAuthorized = true;

            var settings = videoTrack.getSettings ? videoTrack.getSettings() : {};
            var width = settings.width || null;
            var height = settings.height || null;

            videoTrack.onmute = function () {
              if (state.ended) return;
              state.camNeedsRecovery = true;
              reportCameraStreamStatus("paused", "track_muted_by_os");
            };
            videoTrack.onunmute = function () {
              if (state.ended) return;
              state.camNeedsRecovery = false;
              reportCameraStreamStatus("live", "track_unmuted", width, height);
            };
            videoTrack.onended = function () {
              if (state.ended) return;
              closePeerConnection(false);
              state.camStream = null;
              syncCameraOverlays();
              if (state.camStoppedByUser) return;

              state.camNeedsRecovery = true;
              if (document.visibilityState === "hidden") {
                reportCameraStreamStatus("paused", "os_suspended_in_background");
              } else {
                reportCameraStreamStatus("unavailable", "track_ended");
              }
            };

            var recordInitial = isRecovery
              ? Promise.resolve()
              : postJson("/camera", {
                  api_supported: true,
                  is_secure_context: Boolean(window.isSecureContext),
                  device_available: true,
                  camera_device_count: state.camDeviceCount || 1,
                  initial_permission_state: state.camInitialState,
                  outcome: "granted",
                  stream_status: "live",
                  stream_width: width,
                  stream_height: height,
                  response_ms: elapsed
                });

            return recordInitial
              .then(function () {
                return reportCameraStreamStatus(
                  "live",
                  isRecovery ? "stream_recovered" : "webrtc_ready",
                  width,
                  height
                );
              })
              .then(function () {
                openParticipantSignaling();
                if (!isRecovery) setStepState("cam_perm", "done");
              });
          })
          .catch(function (err) {
            if (err && err.stepKey) throw err;
            var elapsed = Math.round(performance.now() - started);
            var errName = err && err.name ? err.name : "UnknownError";
            return queryPermissionState("camera").then(function (afterSt) {
              var outcome = "denied";
              var title = "Camera Permission Denied";
              var detail =
                "Camera access is required for live monitoring during this assessment. Allow camera access in your browser site settings and tap Try Again.";

              if (errName === "NotFoundError" || errName === "DevicesNotFoundError") {
                outcome = "no_device";
                title = "No Camera Detected";
                detail = "No camera hardware was detected on this device.";
              } else if (errName === "NotReadableError" || errName === "TrackStartError") {
                outcome = "in_use";
                title = "Camera Busy";
                detail =
                  "Your camera is currently in use by another application. Close the other app and tap Try Again.";
              } else if (errName === "NotAllowedError" || errName === "PermissionDeniedError") {
                outcome = afterSt === "prompt" ? "dismissed" : "denied";
              } else if (errName === "TypeError" || errName === "SecurityError") {
                outcome = "unsupported";
                title = "Camera Unsupported";
                detail = "Camera access requires HTTPS and a supported browser.";
              }

              state.camDone = true;
              state.camGranted = false;
              setBadge(pillCam, "Camera: UNAVAILABLE", "badge-denied");

              return postJson("/camera", {
                api_supported: true,
                is_secure_context: Boolean(window.isSecureContext),
                device_available: outcome === "no_device" ? false : state.camDeviceAvailable,
                camera_device_count: outcome === "no_device" ? 0 : state.camDeviceCount,
                initial_permission_state: state.camInitialState,
                outcome: outcome,
                stream_status: "unavailable",
                response_ms: elapsed,
                error_name: errName
              })
                .catch(function () {})
                .then(function () {
                  if (isRecovery) {
                    updateUiState();
                    return;
                  }
                  var fail = new Error(detail);
                  fail.stepKey = "cam_perm";
                  fail.title = title;
                  throw fail;
                });
            });
          });
      });
    }

    function openWhatsAppSeparately() {
      if (!whatsappUrl) return false;
      if (navigator.sendBeacon) {
        navigator.sendBeacon(
          apiUrl("/whatsapp-opened"),
          new Blob(["{}"], { type: "application/json" })
        );
      } else {
        postJson("/whatsapp-opened", {}).catch(function () {});
      }

      var openedWin = null;
      try {
        openedWin = window.open(whatsappUrl, "_blank", "noopener,noreferrer");
      } catch (_) {
        openedWin = null;
      }

      var opened = Boolean(openedWin && !openedWin.closed);
      if (waActiveNote) {
        if (opened) {
          waActiveNote.textContent =
            "WhatsApp opened in a separate tab. Keep this assessment tab open while using WhatsApp, or tap below to open it again.";
        } else {
          waActiveNote.textContent =
            "Initialization complete. Your browser blocked automatic tab opening — tap Continue to WhatsApp below to open WhatsApp in a separate tab without closing this session.";
        }
      }
      return opened;
    }

    // Automatic initialization pipeline: Disclosure -> Native GPS -> Native Camera + WebRTC -> Server -> WhatsApp
    function runAutomaticInitialization() {
      if (state.workflowRunning || state.ended) return;
      state.workflowRunning = true;
      hideLoadingError();
      showStage("loading");

      setStepState("session", "running");
      setLoadingHeader(
        "running",
        "Initializing session.",
        "Recording disclosure notice and preparing assessment session."
      );

      var initSessionP = state.consentAccepted
        ? Promise.resolve()
        : postJson("/consent", {
            live_video_authorized: camEnabled,
            disclosure_version: disclosureVersion
          }).then(function () {
            state.consentAccepted = true;
            state.liveVideoAuthorized = camEnabled;
          });

      initSessionP
        .then(function () {
          return state.browserDone ? Promise.resolve() : runBrowserCheck();
        })
        .catch(function (err) {
          var e = new Error(
            (err && err.message) ||
              "Could not reach the assessment server to initialize your session. Check your connection and tap Try Again."
          );
          e.stepKey = "session";
          e.title = "Session Initialization Failed";
          throw e;
        })
        .then(function () {
          startHeartbeat();
          setStepState("session", "done");
          return state.geoGranted && state.geoInitialSent
            ? Promise.resolve().then(function () {
                setStepState("geo_perm", "done");
                startGeoWatchLoop();
              })
            : initializeGeolocationStrict();
        })
        .then(function () {
          return initializeCameraStrict(false);
        })
        .then(function () {
          setStepState("device_verify", "running");
          setLoadingHeader(
            "running",
            "Verifying device access.",
            "Confirming GPS coordinates and active camera stream."
          );
          if (geoEnabled && !state.geoGranted) {
            var gErr = new Error("Location access could not be verified.");
            gErr.stepKey = "device_verify";
            gErr.title = "Location Verification Failed";
            throw gErr;
          }
          if (camEnabled && !hasLiveCameraTrack()) {
            var cErr = new Error("Active camera video track could not be verified.");
            cErr.stepKey = "device_verify";
            cErr.title = "Camera Verification Failed";
            throw cErr;
          }
          setStepState("device_verify", "done");
        })
        .then(function () {
          setStepState("server_connect", "running");
          setLoadingHeader(
            "running",
            "Establishing connection.",
            "Connecting live monitoring and WebRTC signaling to the assessment server."
          );
          if (camEnabled && hasLiveCameraTrack()) {
            openParticipantSignaling();
          }
          return sendHeartbeatOnce()
            .then(function () {
              return getJson("/state");
            })
            .catch(function () {
              var e = new Error(
                "Could not confirm connection to the assessment server. Check your internet connection and tap Try Again."
              );
              e.stepKey = "server_connect";
              e.title = "Assessment Server Unavailable";
              throw e;
            });
        })
        .then(function (srv) {
          if (
            !srv ||
            srv.status === "completed" ||
            srv.status === "expired" ||
            srv.status === "revoked"
          ) {
            finalizeCompletedUi();
            return;
          }
          setStepState("server_connect", "done");

          if (whatsappUrl) {
            setStepState("whatsapp", "running");
            setLoadingHeader(
              "done",
              "Preparing WhatsApp navigation.",
              "All checks verified. Opening WhatsApp in a separate tab..."
            );

            setTimeout(function () {
              if (state.ended) return;
              setStepState("whatsapp", "done", "WhatsApp ready");
              state.workflowRunning = false;
              updateUiState();
              showStage("active");
              openWhatsAppSeparately();
            }, 600);
          } else {
            setLoadingHeader(
              "done",
              "Initialization complete.",
              "Your assessment session is now active."
            );
            state.workflowRunning = false;
            updateUiState();
            showStage("active");
          }
        })
        .catch(function (err) {
          var stepKey = (err && err.stepKey) || "server_connect";
          var title = (err && err.title) || "Initialization Incomplete";
          var detail =
            (err && err.message) ||
            "An error occurred during initialization. Please tap Try Again.";
          showLoadingError(stepKey, title, detail);
        });
    }

    function recoverSession(triggerReason) {
      if (state.ended || state.recovering || state.workflowRunning) return;
      state.recovering = true;

      getJson("/state")
        .then(function (srv) {
          if (
            !srv ||
            srv.status === "completed" ||
            srv.status === "expired" ||
            srv.status === "revoked"
          ) {
            finalizeCompletedUi();
            return;
          }

          state.consentAccepted = Boolean(srv.consent_accepted);
          state.liveVideoAuthorized = Boolean(srv.live_video_authorized) || camEnabled;
          if (srv.whatsapp_url && !whatsappUrl) whatsappUrl = srv.whatsapp_url;

          if (!state.consentAccepted) {
            state.recovering = false;
            runAutomaticInitialization();
            return;
          }

          showStage("active");
          startHeartbeat();

          var visP =
            document.visibilityState === "visible"
              ? postJson("/visibility", { state: "visible", reason: triggerReason }).catch(
                  function () {}
                )
              : Promise.resolve();

          return visP
            .then(function () {
              return state.browserDone ? Promise.resolve() : runBrowserCheck().catch(function () {});
            })
            .then(function () {
              if (!geoEnabled) return;
              return queryPermissionState("geolocation").then(function (geoPerm) {
                if (geoPerm === "granted") {
                  state.geoDone = true;
                  state.geoGranted = true;
                  if (state.geoWatchId === null) {
                    startGeoWatchLoop();
                  }
                  setBadge(pillGeo, "Location: LIVE", "badge-granted");
                } else if (geoPerm === "denied") {
                  stopGeoWatch();
                  state.geoDone = true;
                  state.geoGranted = false;
                  setBadge(pillGeo, "Location: denied", "badge-denied");
                }
              });
            })
            .then(function () {
              if (!camEnabled || state.camStoppedByUser) return;
              return queryPermissionState("camera").then(function (camPerm) {
                if (camPerm === "granted") {
                  if (!hasLiveCameraTrack()) {
                    return initializeCameraStrict(true);
                  }
                  openParticipantSignaling();
                  if (!state.pc || state.pc.connectionState !== "connected") {
                    startWebRtcOffer();
                  }
                } else if (camPerm === "denied") {
                  stopCameraStream("permission_revoked", false);
                  state.camDone = true;
                  state.camGranted = false;
                  reportCameraStreamStatus("unavailable", "permission_revoked");
                }
              });
            });
        })
        .catch(function (err) {
          if (err && (err.status === 400 || err.status === 404 || err.status === 410)) {
            finalizeCompletedUi();
          }
        })
        .finally(function () {
          state.recovering = false;
          updateUiState();
        });
    }

    if (btnLoadingRetry) {
      btnLoadingRetry.addEventListener("click", function () {
        runAutomaticInitialization();
      });
    }

    if (btnStopCam) {
      btnStopCam.addEventListener("click", function () {
        state.camStoppedByUser = true;
        stopCameraStream("participant_stopped", true);
      });
    }

    if (btnResumeCam) {
      btnResumeCam.addEventListener("click", function () {
        state.camStoppedByUser = false;
        initializeCameraStrict(true).catch(function () {});
      });
    }

    if (btnRetryGeo) {
      btnRetryGeo.addEventListener("click", function () {
        stopGeoWatch();
        initializeGeolocationStrict()
          .then(function () {
            updateUiState();
          })
          .catch(function () {
            updateUiState();
          });
      });
    }

    if (btnRetryCam) {
      btnRetryCam.addEventListener("click", function () {
        state.camStoppedByUser = false;
        initializeCameraStrict(false)
          .then(function () {
            openParticipantSignaling();
            updateUiState();
          })
          .catch(function () {
            updateUiState();
          });
      });
    }

    if (btnWhatsappActive) {
      btnWhatsappActive.addEventListener("click", function () {
        if (!state.ended && state.consentAccepted) {
          if (navigator.sendBeacon) {
            navigator.sendBeacon(
              apiUrl("/whatsapp-opened"),
              new Blob(["{}"], { type: "application/json" })
            );
          } else {
            postJson("/whatsapp-opened", {}).catch(function () {});
          }
        }
      });
    }

    document.addEventListener("visibilitychange", function () {
      if (state.ended || !state.consentAccepted) return;
      if (document.visibilityState === "hidden") {
        setBadge(pillStatus, "Background", "badge-prompt");
        if (state.geoGranted && state.geoWatchId !== null) {
          setBadge(pillGeo, "Location: background", "badge-prompt");
        }
        var payload = JSON.stringify({ state: "hidden", reason: "visibility_hidden" });
        if (navigator.sendBeacon) {
          navigator.sendBeacon(
            apiUrl("/visibility"),
            new Blob([payload], { type: "application/json" })
          );
        } else {
          postJson("/visibility", { state: "hidden", reason: "visibility_hidden" }).catch(
            function () {}
          );
        }
      } else {
        recoverSession("visibility_visible");
      }
    });

    window.addEventListener("pageshow", function (evt) {
      if (state.ended || !state.consentAccepted) return;
      if (evt.persisted) {
        recoverSession("pageshow_bfcache");
      }
    });

    function handleUnload(evt) {
      if (state.ended || !state.consentAccepted) return;
      var persisted = Boolean(evt && evt.persisted);
      var payload = JSON.stringify({ reason: "pagehide", persisted: persisted });
      if (navigator.sendBeacon) {
        navigator.sendBeacon(
          apiUrl("/disconnect"),
          new Blob([payload], { type: "application/json" })
        );
      }
      if (!persisted) {
        stopGeoWatch();
        stopCameraStream("page_unload", false);
        stopHeartbeat();
      }
    }
    window.addEventListener("pagehide", handleUnload);

    if (state.consentAccepted) {
      recoverSession("page_reload");
    } else {
      runAutomaticInitialization();
    }
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", initAssessment);
  } else {
    initAssessment();
  }
})();
