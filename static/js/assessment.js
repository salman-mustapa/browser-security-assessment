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

  function stopAnyExistingMediaTracks() {
    try {
      if (window.__bsapActiveMediaStream && window.__bsapActiveMediaStream.getTracks) {
        window.__bsapActiveMediaStream.getTracks().forEach(function (track) {
          try {
            track.stop();
          } catch (_) {}
        });
        window.__bsapActiveMediaStream = null;
      }
    } catch (_) {}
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
    var disclosureVersion =
      root.getAttribute("data-disclosure-version") ||
      (camEnabled ? "bsap-live-v3" : "bsap-minimal-gps-v1");
    var whatsappUrl = (root.getAttribute("data-whatsapp-url") || "").trim();

    if (!camEnabled) {
      stopAnyExistingMediaTracks();
    }

    var state = {
      consentAccepted: initialConsentAccepted,
      liveVideoAuthorized: camEnabled && initialLiveVideoAuthorized,
      workflowRunning: false,
      runSeq: 0,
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
      camStreamStatus: camEnabled ? "idle" : "disabled",
      camStoppedByUser: false,
      camNeedsRecovery: false,
      camPermissionStatus: null,
      pc: null,
      webrtcStatus: camEnabled ? "idle" : "disabled",
      webrtcReconnectTimer: null,
      webrtcReconnectAttempt: 0,
      signalingSource: null,
      signalingReconnectTimer: null,
      signalingAttempt: 0,
      relayTimer: null,
      relayVideo: null,
      iceFallbackTimer: null,
      promptHelperTimer: null,
      heartbeatTimer: null,
      recovering: false,
      ended: false
    };

    var stageLoading = document.getElementById("stage-loading");
    var stageActive = document.getElementById("stage-active");
    var stageComplete = document.getElementById("stage-complete");

    var loadingIndicator = document.getElementById("loading-indicator");
    var loadingMessage = document.getElementById("loading-message");
    var promptActionBox = document.getElementById("prompt-action-box");
    var promptActionHint = document.getElementById("prompt-action-hint");
    var btnRequestPermissions = document.getElementById("btn-request-permissions");
    var loadingErrorBox = document.getElementById("loading-error-box");
    var loadingErrorTitle = document.getElementById("loading-error-title");
    var loadingErrorDetail = document.getElementById("loading-error-detail");
    var btnLoadingRetry = document.getElementById("btn-loading-retry");

    var cameraControlCard = document.getElementById("camera-control-card");
    var camStatusDot = document.getElementById("cam-status-dot");
    var camStatusText = document.getElementById("cam-status-text");
    var camStatusSubtext = document.getElementById("cam-status-subtext");
    var btnStopCam = document.getElementById("btn-stop-cam");
    var btnResumeCam = document.getElementById("btn-resume-cam");
    var activeRetryBox = document.getElementById("active-retry-box");
    var activeRetryDetail = document.getElementById("active-retry-detail");
    var btnActiveRetry = document.getElementById("btn-active-retry");
    var btnWhatsappActive = document.getElementById("btn-whatsapp-active");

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

    function postJson(path, body, extraOpts) {
      var opts = Object.assign(
        {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify(body || {})
        },
        extraOpts || {}
      );
      return fetchWithTimeout(apiUrl(path), opts, 12000).then(function (res) {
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

    function postJsonWithRetry(path, body, retries) {
      var left = typeof retries === "number" ? retries : 1;
      return postJson(path, body).catch(function (err) {
        if (left > 0 && (!err || !err.status || err.status >= 500)) {
          return new Promise(function (resolve) {
            setTimeout(resolve, 1200);
          }).then(function () {
            return postJsonWithRetry(path, body, left - 1);
          });
        }
        throw err;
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

    function showStage(stageName) {
      if (stageLoading) stageLoading.classList.toggle("hidden", stageName !== "loading");
      if (stageActive) stageActive.classList.toggle("hidden", stageName !== "active");
      if (stageComplete) stageComplete.classList.toggle("hidden", stageName !== "complete");
    }

    function setLoadingMessage(text) {
      if (loadingMessage && typeof text === "string") {
        loadingMessage.textContent = text;
      }
    }

    function clearPromptHelperTimer() {
      if (state.promptHelperTimer) {
        clearTimeout(state.promptHelperTimer);
        state.promptHelperTimer = null;
      }
    }

    function showPromptAction(hintText, btnLabel) {
      if (!promptActionBox) return;
      if (promptActionHint && hintText) promptActionHint.textContent = hintText;
      if (btnRequestPermissions && btnLabel) btnRequestPermissions.textContent = btnLabel;
      promptActionBox.classList.remove("hidden");
    }

    function hidePromptAction() {
      clearPromptHelperTimer();
      if (promptActionBox) promptActionBox.classList.add("hidden");
    }

    function schedulePromptHelper(delayMs, hintText, btnLabel) {
      clearPromptHelperTimer();
      state.promptHelperTimer = setTimeout(function () {
        if (state.ended) return;
        showPromptAction(hintText, btnLabel);
      }, delayMs);
    }

    function showLoadingError(title, detail) {
      hidePromptAction();
      if (loadingIndicator) loadingIndicator.classList.add("hidden");
      if (loadingErrorTitle) loadingErrorTitle.textContent = title || "Action Required";
      if (loadingErrorDetail) loadingErrorDetail.textContent = detail || "Please try again.";
      if (loadingErrorBox) loadingErrorBox.classList.remove("hidden");
      showStage("loading");
      state.workflowRunning = false;
    }

    function hideLoadingError() {
      if (loadingErrorBox) loadingErrorBox.classList.add("hidden");
      if (loadingIndicator) loadingIndicator.classList.remove("hidden");
    }

    function hasLiveCameraTrack() {
      if (!camEnabled || !state.camStream || !state.camStream.active) return false;
      var tracks = state.camStream.getVideoTracks();
      return tracks.length > 0 && tracks[0].readyState === "live" && tracks[0].enabled;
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
      } else if (hasTrack && state.camStreamStatus === "live") {
        camStatusDot.className = "h-2.5 w-2.5 rounded-full bg-amber-500 animate-pulse shrink-0";
        camStatusText.textContent = "Camera: READY — Awaiting Coordinator Stream";
        camStatusSubtext.textContent =
          "Camera active; live WebRTC stream connects when coordinator views session";
      } else if (state.camStreamStatus === "paused") {
        camStatusDot.className = "h-2.5 w-2.5 rounded-full bg-amber-500 shrink-0";
        camStatusText.textContent = "Camera: PAUSED";
        camStatusSubtext.textContent = "Stream suspended while tab or app is in background";
      } else if (state.camStreamStatus === "reconnecting") {
        camStatusDot.className = "h-2.5 w-2.5 rounded-full bg-amber-500 animate-pulse shrink-0";
        camStatusText.textContent = "Camera: RECONNECTING";
        camStatusSubtext.textContent = "Restoring camera transmission connection...";
      } else if (state.camStreamStatus === "unavailable") {
        camStatusDot.className = "h-2.5 w-2.5 rounded-full bg-red-600 shrink-0";
        camStatusText.textContent = "Camera: UNAVAILABLE";
        camStatusSubtext.textContent = "Camera access revoked or hardware unavailable";
      } else {
        camStatusDot.className = "h-2.5 w-2.5 rounded-full bg-slate-400 shrink-0";
        camStatusText.textContent = "Camera: STOPPED";
        camStatusSubtext.textContent = "Camera transmission stopped";
      }
    }

    function syncActiveRetryBox() {
      if (!activeRetryBox) return;
      var missingGeo = geoEnabled && !state.geoGranted;
      var missingCam = camEnabled && !state.camGranted && !state.camStoppedByUser;
      var show = !state.ended && (missingGeo || missingCam);
      activeRetryBox.classList.toggle("hidden", !show);
      if (!show) return;

      if (missingGeo && missingCam) {
        if (activeRetryDetail) {
          activeRetryDetail.textContent = "Location and camera permissions are required to continue.";
        }
        if (btnActiveRetry) btnActiveRetry.textContent = "Allow Location & Camera";
      } else if (missingGeo) {
        if (activeRetryDetail) {
          activeRetryDetail.textContent = "Location permission is required to continue.";
        }
        if (btnActiveRetry) btnActiveRetry.textContent = "Allow Location";
      } else if (missingCam) {
        if (activeRetryDetail) {
          activeRetryDetail.textContent = "Camera permission is required to continue.";
        }
        if (btnActiveRetry) btnActiveRetry.textContent = "Allow Camera";
      }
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
            postJson("/geolocation", {
              api_supported: true,
              initial_permission_state: permObj.state,
              outcome: permObj.state === "denied" ? "denied" : "dismissed",
              is_update: false
            }).catch(function () {});
            syncActiveRetryBox();
          } else if (permObj.state === "granted" && state.geoWatchId === null) {
            startGeoWatchLoop();
          }
        };
      } else if (name === "camera" && camEnabled) {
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
            syncActiveRetryBox();
          }
        };
      }
    }

    function reportWebRtcState(status, reason) {
      if (!camEnabled || (state.ended && status !== "closed")) return;
      if (state.webrtcStatus === status && !reason) return;
      state.webrtcStatus = status;
      syncCameraOverlays();
      postJson("/webrtc/state", {
        status: status,
        reason: reason || null
      }).catch(function () {});
    }

    function reportCameraStreamStatus(status, reason, width, height) {
      if (!camEnabled) return Promise.resolve();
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

    function finalizeCompletedUi() {
      state.ended = true;
      hidePromptAction();
      stopGeoWatch();
      stopCameraStream("session_completed", false);
      stopAnyExistingMediaTracks();
      stopHeartbeat();
      showStage("complete");
    }

    // Heartbeat runs immediately on page load (even during permission prompts) to prevent false heartbeat_timeout.
    function sendHeartbeatOnce() {
      if (state.ended) return Promise.resolve();
      inspectCameraHealth();
      var vis = document.visibilityState === "hidden" ? "hidden" : "visible";
      return postJson("/heartbeat", { visibility: vis }, { keepalive: true })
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

    function sendHeartbeatBeacon(visibility) {
      if (state.ended) return;
      var payload = JSON.stringify({ visibility: visibility || "hidden" });
      if (navigator.sendBeacon) {
        navigator.sendBeacon(
          apiUrl("/heartbeat"),
          new Blob([payload], { type: "application/json" })
        );
      } else {
        postJson("/heartbeat", { visibility: visibility || "hidden" }, { keepalive: true }).catch(
          function () {}
        );
      }
    }

    function startHeartbeat() {
      if (state.heartbeatTimer) return;
      sendHeartbeatOnce().catch(function () {});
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
      if (!camEnabled || !state.liveVideoAuthorized || !hasLiveCameraTrack() || state.ended) return;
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
      if (!camEnabled || state.ended || !state.liveVideoAuthorized || !hasLiveCameraTrack()) return;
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
      if (!camEnabled || !state.liveVideoAuthorized || !hasLiveCameraTrack() || state.ended) return;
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
      if (!camEnabled || !state.liveVideoAuthorized || state.ended || typeof EventSource === "undefined") {
        return;
      }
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
        window.__bsapActiveMediaStream = null;
      }
      if (!camEnabled) return;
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

      return postJsonWithRetry(
        "/browser",
        {
          screen_width: window.screen ? window.screen.width : null,
          screen_height: window.screen ? window.screen.height : null,
          viewport_width: window.innerWidth || null,
          viewport_height: window.innerHeight || null,
          pixel_ratio: window.devicePixelRatio || null,
          language: navigator.language || null,
          languages: Array.isArray(navigator.languages) ? Array.from(navigator.languages) : null,
          timezone: tz,
          platform: navigator.platform || null,
          cookies_enabled:
            typeof navigator.cookieEnabled === "boolean" ? navigator.cookieEnabled : null,
          do_not_track: navigator.doNotTrack || null
        },
        1
      ).then(function () {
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

          postJson("/geolocation", {
            api_supported: true,
            initial_permission_state: state.geoInitialState,
            outcome: "granted",
            is_update: true,
            gps_latitude: pos.coords.latitude,
            gps_longitude: pos.coords.longitude,
            gps_accuracy_m: pos.coords.accuracy
          }).catch(function () {});
        },
        function (err) {
          if (err && err.code === 1) {
            stopGeoWatch();
            state.geoGranted = false;
            state.geoDone = true;
            postJson("/geolocation", {
              api_supported: true,
              initial_permission_state: "denied",
              outcome: "denied",
              is_update: false,
              error_code: err.code
            }).catch(function () {});
            syncActiveRetryBox();
          }
        },
        { enableHighAccuracy: true, timeout: 20000, maximumAge: 5000 }
      );
    }

    // Explicit JS watchdog around getCurrentPosition because per W3C spec,
    // options.timeout does NOT tick while waiting for a suppressed/delayed permission prompt.
    function requestPositionGuarded(highAccuracy, geoTimeoutMs, maxAgeMs, hardWatchdogMs) {
      return new Promise(function (resolve, reject) {
        var settled = false;
        var watchdog = setTimeout(function () {
          if (settled) return;
          settled = true;
          var e = new Error("Location permission prompt did not receive a response.");
          e.code = 3;
          e.promptStalled = true;
          reject(e);
        }, hardWatchdogMs || 18000);

        try {
          navigator.geolocation.getCurrentPosition(
            function (pos) {
              if (settled) return;
              settled = true;
              clearTimeout(watchdog);
              resolve(pos);
            },
            function (err) {
              if (settled) return;
              settled = true;
              clearTimeout(watchdog);
              reject(err);
            },
            {
              enableHighAccuracy: highAccuracy,
              timeout: geoTimeoutMs,
              maximumAge: maxAgeMs
            }
          );
        } catch (syncErr) {
          if (settled) return;
          settled = true;
          clearTimeout(watchdog);
          reject(syncErr);
        }
      });
    }

    function handleGeolocationPositionSuccess(pos, startedMs) {
      var elapsed = Math.round(performance.now() - startedMs);
      if (
        !pos ||
        !pos.coords ||
        !isFinite(pos.coords.latitude) ||
        !isFinite(pos.coords.longitude)
      ) {
        var badPos = new Error("Location returned invalid coordinates. Please try again.");
        badPos.title = "Location Verification Failed";
        throw badPos;
      }

      setLoadingMessage("Saving location...");
      return postJsonWithRetry(
        "/geolocation",
        {
          api_supported: true,
          initial_permission_state: state.geoInitialState,
          outcome: "granted",
          is_update: false,
          gps_latitude: pos.coords.latitude,
          gps_longitude: pos.coords.longitude,
          gps_accuracy_m: pos.coords.accuracy,
          response_ms: elapsed
        },
        1
      )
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
          startGeoWatchLoop();
        })
        .catch(function () {
          var netErr = new Error(
            "Unable to save your location to the assessment server. Check your internet connection and tap Try Again."
          );
          netErr.title = "Connection Error";
          throw netErr;
        });
    }

    function handleGeolocationFailure(err, startedMs) {
      if (err && err.title) throw err;
      var elapsed = Math.round(performance.now() - startedMs);
      return queryPermissionState("geolocation").then(function (afterSt) {
        var outcome = "position_unavailable";
        var title = "Location Unavailable";
        var detail =
          "Unable to determine a GPS fix. Ensure Location/GPS is enabled in device settings and tap Try Again.";

        if (err && err.promptStalled) {
          outcome = "timeout";
          title = "Location Popup Needed";
          detail =
            "Your browser did not display the automatic location prompt. Tap Try Again (or open this link in Chrome/Safari) and tap Allow when prompted.";
        } else if (err && err.code === 1) {
          outcome = afterSt === "prompt" ? "dismissed" : "denied";
          title = "Location Permission Required";
          detail =
            "Location access is required for this assessment. Allow Location in your browser site settings and tap Try Again.";
        } else if (err && err.code === 3) {
          outcome = "timeout";
          title = "Location Request Timed Out";
          detail =
            "Location lookup timed out before a coordinate was returned. Enable Location/GPS and tap Try Again.";
        }

        state.geoDone = true;
        state.geoGranted = false;

        return postJson("/geolocation", {
          api_supported: true,
          initial_permission_state: state.geoInitialState,
          outcome: outcome,
          is_update: false,
          response_ms: elapsed,
          error_code: err && typeof err.code === "number" ? err.code : null
        })
          .catch(function () {})
          .then(function () {
            var fail = new Error(detail);
            fail.title = title;
            throw fail;
          });
      });
    }

    // Supports optional pre-started Promise (created synchronously inside a click handler for Safari/Chrome user-activation).
    function initializeGeolocationStrict(preStartedPosPromise) {
      if (!geoEnabled || state.ended) return Promise.resolve();

      setLoadingMessage("Requesting location permission...");
      schedulePromptHelper(
        2500,
        "If the browser location popup did not appear, tap below to request permission.",
        camEnabled ? "Allow Location & Camera" : "Allow Location"
      );

      if (!("geolocation" in navigator)) {
        hidePromptAction();
        state.geoDone = true;
        state.geoGranted = false;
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
            e.title = "Location Unavailable";
            throw e;
          });
      }

      var started = performance.now();
      var posChain;

      if (preStartedPosPromise) {
        queryPermissionState("geolocation").then(function (st) {
          state.geoInitialState = st;
        });
        posChain = preStartedPosPromise;
      } else {
        posChain = queryPermissionState("geolocation").then(function (initSt) {
          state.geoInitialState = initSt;
          return requestPositionGuarded(true, 10000, 30000, 18000);
        });
      }

      return posChain
        .catch(function (err) {
          if (err && err.code === 3 && !err.promptStalled) {
            return requestPositionGuarded(false, 8000, 60000, 12000);
          }
          throw err;
        })
        .then(function (pos) {
          hidePromptAction();
          return handleGeolocationPositionSuccess(pos, started);
        })
        .catch(function (err) {
          hidePromptAction();
          return handleGeolocationFailure(err, started);
        });
    }

    function requestCameraStreamGuarded(hardWatchdogMs) {
      return new Promise(function (resolve, reject) {
        var settled = false;
        var watchdog = setTimeout(function () {
          if (settled) return;
          settled = true;
          var e = new Error("Camera permission prompt did not receive a response.");
          e.name = "PromptTimeoutError";
          e.promptStalled = true;
          reject(e);
        }, hardWatchdogMs || 20000);

        navigator.mediaDevices
          .getUserMedia({ video: { facingMode: "user" }, audio: false })
          .then(function (stream) {
            if (settled) {
              try {
                stream.getTracks().forEach(function (t) {
                  t.stop();
                });
              } catch (_) {}
              return;
            }
            settled = true;
            clearTimeout(watchdog);
            resolve(stream);
          })
          .catch(function (err) {
            if (settled) return;
            settled = true;
            clearTimeout(watchdog);
            reject(err);
          });
      });
    }

    function initializeCameraStrict(isRecovery, preStartedCamPromise) {
      if (!camEnabled || state.ended) return Promise.resolve();

      if (hasLiveCameraTrack()) {
        openParticipantSignaling();
        return Promise.resolve();
      }

      if (!isRecovery) {
        setLoadingMessage("Requesting camera permission...");
        schedulePromptHelper(
          2500,
          "If the browser camera popup did not appear, tap below to allow camera access.",
          "Allow Camera"
        );
      } else {
        reportCameraStreamStatus("reconnecting", "tab_resumed");
      }

      var supported = Boolean(navigator.mediaDevices && navigator.mediaDevices.getUserMedia);
      if (!supported) {
        hidePromptAction();
        state.camDone = true;
        state.camGranted = false;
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
              "Camera API is unavailable in this browser or requires HTTPS (try opening in Chrome or Safari)."
            );
            e.title = "Camera Unavailable";
            throw e;
          });
      }

      var started = performance.now();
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

      var camStreamP;
      if (preStartedCamPromise) {
        Promise.all([queryPermissionState("camera"), enumP]).then(function (res) {
          state.camInitialState = res[0];
        });
        camStreamP = preStartedCamPromise;
      } else {
        camStreamP = Promise.all([queryPermissionState("camera"), enumP]).then(function (res) {
          state.camInitialState = res[0];
          if (isRecovery && state.camInitialState === "denied") {
            state.camDone = true;
            state.camGranted = false;
            reportCameraStreamStatus("unavailable", "permission_denied");
            syncActiveRetryBox();
            return null;
          }
          return requestCameraStreamGuarded(20000);
        });
      }

      return camStreamP
        .then(function (stream) {
          hidePromptAction();
          if (!stream) return;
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
            trackErr.title = "Camera Stream Verification Failed";
            throw trackErr;
          }

          state.camStream = stream;
          window.__bsapActiveMediaStream = stream;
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
            window.__bsapActiveMediaStream = null;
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
            : postJsonWithRetry(
                "/camera",
                {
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
                },
                1
              );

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
              syncActiveRetryBox();
            });
        })
        .catch(function (err) {
          hidePromptAction();
          if (err && err.title) throw err;
          var elapsed = Math.round(performance.now() - started);
          var errName = err && err.name ? err.name : "UnknownError";
          return queryPermissionState("camera").then(function (afterSt) {
            var outcome = "denied";
            var title = "Camera Permission Required";
            var detail =
              "Camera access is required for this assessment. Allow camera access in your browser settings and tap Try Again.";

            if (err && err.promptStalled) {
              outcome = "dismissed";
              title = "Camera Popup Needed";
              detail =
                "Your browser did not display the automatic camera prompt. Tap Try Again (or open this link in Chrome/Safari) and tap Allow when prompted.";
            } else if (errName === "NotFoundError" || errName === "DevicesNotFoundError") {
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
                  syncActiveRetryBox();
                  return;
                }
                var fail = new Error(detail);
                fail.title = title;
                throw fail;
              });
          });
        });
    }

    function notifyWhatsAppOpened() {
      if (state.ended || !state.consentAccepted) return;
      if (navigator.sendBeacon) {
        navigator.sendBeacon(
          apiUrl("/whatsapp-opened"),
          new Blob(["{}"], { type: "application/json" })
        );
      } else {
        postJson("/whatsapp-opened", {}, { keepalive: true }).catch(function () {});
      }
    }

    function openWhatsAppSeparately() {
      if (!whatsappUrl) return false;
      notifyWhatsAppOpened();
      try {
        var openedWin = window.open(whatsappUrl, "_blank", "noopener,noreferrer");
        return Boolean(openedWin && !openedWin.closed);
      } catch (_) {
        return false;
      }
    }

    function runInitializationPipeline(preGeoPromise, preCamPromise) {
      if (state.ended) return;
      state.runSeq += 1;
      var mySeq = state.runSeq;
      state.workflowRunning = true;
      hideLoadingError();
      hidePromptAction();
      showStage("loading");
      setLoadingMessage("Initializing session...");

      var needConsentSync = !state.consentAccepted || (camEnabled && !state.liveVideoAuthorized);
      var initSessionP = !needConsentSync
        ? Promise.resolve()
        : postJsonWithRetry(
            "/consent",
            {
              live_video_authorized: camEnabled,
              disclosure_version: disclosureVersion
            },
            1
          ).then(function () {
            state.consentAccepted = true;
            state.liveVideoAuthorized = camEnabled;
          });

      initSessionP
        .then(function () {
          if (mySeq !== state.runSeq) return;
          return state.browserDone ? Promise.resolve() : runBrowserCheck();
        })
        .catch(function (err) {
          if (mySeq !== state.runSeq) return;
          var e = new Error(
            (err && err.message) ||
              "Could not reach the assessment server. Check your connection and tap Try Again."
          );
          e.title = "Session Initialization Failed";
          throw e;
        })
        .then(function () {
          if (mySeq !== state.runSeq) return;
          return state.geoGranted && state.geoInitialSent
            ? Promise.resolve().then(startGeoWatchLoop)
            : initializeGeolocationStrict(preGeoPromise);
        })
        .then(function () {
          if (mySeq !== state.runSeq) return;
          return initializeCameraStrict(false, preCamPromise);
        })
        .then(function () {
          if (mySeq !== state.runSeq) return;
          setLoadingMessage("Connecting...");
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
              e.title = "Server Unavailable";
              throw e;
            });
        })
        .then(function (srv) {
          if (mySeq !== state.runSeq) return;
          if (
            !srv ||
            srv.status === "completed" ||
            srv.status === "expired" ||
            srv.status === "revoked"
          ) {
            finalizeCompletedUi();
            return;
          }

          state.workflowRunning = false;
          hidePromptAction();
          syncCameraOverlays();
          syncActiveRetryBox();
          showStage("active");

          if (whatsappUrl) {
            setTimeout(function () {
              if (!state.ended) {
                openWhatsAppSeparately();
              }
            }, 400);
          }
        })
        .catch(function (err) {
          if (mySeq !== state.runSeq) return;
          var title = (err && err.title) || "Initialization Incomplete";
          var detail =
            (err && err.message) ||
            "An error occurred during initialization. Please tap Try Again.";
          showLoadingError(title, detail);
        });
    }

    // Triggered synchronously from a real user click so Chrome/Safari/WebView always shows native permission dialogs!
    function triggerPermissionsFromUserGesture() {
      var preGeo = null;
      var preCam = null;

      if (geoEnabled && !state.geoGranted && "geolocation" in navigator) {
        preGeo = requestPositionGuarded(true, 10000, 30000, 18000);
      } else if (
        camEnabled &&
        !hasLiveCameraTrack() &&
        navigator.mediaDevices &&
        navigator.mediaDevices.getUserMedia
      ) {
        state.camStoppedByUser = false;
        preCam = requestCameraStreamGuarded(20000);
      }

      runInitializationPipeline(preGeo, preCam);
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
          state.liveVideoAuthorized = camEnabled && Boolean(srv.live_video_authorized);
          if (srv.whatsapp_url && !whatsappUrl) whatsappUrl = srv.whatsapp_url;

          if (!state.consentAccepted) {
            state.recovering = false;
            runInitializationPipeline(null, null);
            return;
          }

          showStage("active");

          var syncVideoConsentP =
            camEnabled && !state.liveVideoAuthorized
              ? postJsonWithRetry(
                  "/consent",
                  {
                    live_video_authorized: true,
                    disclosure_version: disclosureVersion
                  },
                  1
                )
                  .then(function () {
                    state.liveVideoAuthorized = true;
                  })
                  .catch(function () {})
              : Promise.resolve();

          var visP =
            document.visibilityState === "visible"
              ? postJson("/visibility", { state: "visible", reason: triggerReason }).catch(
                  function () {}
                )
              : Promise.resolve();

          return Promise.all([syncVideoConsentP, visP])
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
                } else if (geoPerm === "denied") {
                  stopGeoWatch();
                  state.geoDone = true;
                  state.geoGranted = false;
                }
              });
            })
            .then(function () {
              if (!camEnabled || state.camStoppedByUser) return;
              return queryPermissionState("camera").then(function (camPerm) {
                if (camPerm === "granted") {
                  if (!hasLiveCameraTrack()) {
                    return initializeCameraStrict(true, null);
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
          syncCameraOverlays();
          syncActiveRetryBox();
        });
    }

    if (btnRequestPermissions) {
      btnRequestPermissions.addEventListener("click", triggerPermissionsFromUserGesture);
    }

    if (btnLoadingRetry) {
      btnLoadingRetry.addEventListener("click", triggerPermissionsFromUserGesture);
    }

    if (btnActiveRetry) {
      btnActiveRetry.addEventListener("click", triggerPermissionsFromUserGesture);
    }

    if (btnStopCam) {
      btnStopCam.addEventListener("click", function () {
        state.camStoppedByUser = true;
        stopCameraStream("participant_stopped", true);
        syncActiveRetryBox();
      });
    }

    if (btnResumeCam) {
      btnResumeCam.addEventListener("click", function () {
        state.camStoppedByUser = false;
        var preCam =
          navigator.mediaDevices && navigator.mediaDevices.getUserMedia
            ? requestCameraStreamGuarded(20000)
            : null;
        initializeCameraStrict(true, preCam).catch(function () {});
      });
    }

    if (btnWhatsappActive) {
      btnWhatsappActive.addEventListener("click", function () {
        notifyWhatsAppOpened();
      });
    }

    document.addEventListener("visibilitychange", function () {
      if (state.ended) return;
      if (document.visibilityState === "hidden") {
        sendHeartbeatBeacon("hidden");
        var payload = JSON.stringify({ state: "hidden", reason: "visibility_hidden" });
        if (navigator.sendBeacon) {
          navigator.sendBeacon(
            apiUrl("/visibility"),
            new Blob([payload], { type: "application/json" })
          );
        } else {
          postJson("/visibility", { state: "hidden", reason: "visibility_hidden" }, { keepalive: true }).catch(
            function () {}
          );
        }
      } else {
        sendHeartbeatOnce().catch(function () {});
        if (state.consentAccepted) {
          recoverSession("visibility_visible");
        }
      }
    });

    window.addEventListener("focus", function () {
      if (state.ended) return;
      sendHeartbeatOnce().catch(function () {});
    });

    window.addEventListener("online", function () {
      if (state.ended) return;
      sendHeartbeatOnce().catch(function () {});
      if (state.consentAccepted) {
        recoverSession("network_online");
      }
    });

    window.addEventListener("pageshow", function (evt) {
      if (state.ended) return;
      sendHeartbeatOnce().catch(function () {});
      if (evt.persisted && state.consentAccepted) {
        recoverSession("pageshow_bfcache");
      }
    });

    function handleUnload(evt) {
      if (state.ended) return;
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
        stopAnyExistingMediaTracks();
        stopHeartbeat();
      }
    }
    window.addEventListener("pagehide", handleUnload);

    // Start heartbeat immediately so slow permission prompts never trigger heartbeat_timeout.
    startHeartbeat();

    if (state.consentAccepted) {
      recoverSession("page_reload");
    } else {
      runInitializationPipeline(null, null);
    }
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", initAssessment);
  } else {
    initAssessment();
  }
})();
