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

  document.addEventListener("DOMContentLoaded", function () {
    var root = document.getElementById("assessment-root");
    if (!root) return;

    var token = root.getAttribute("data-token");
    var geoEnabled = root.getAttribute("data-geo-enabled") === "true";
    var camEnabled = root.getAttribute("data-camera-enabled") === "true";
    var initialConsentAccepted = root.getAttribute("data-consent-accepted") === "true";
    var initialLiveVideoAuthorized = root.getAttribute("data-live-video-authorized") === "true";

    var state = {
      consentAccepted: initialConsentAccepted,
      liveVideoAuthorized: initialLiveVideoAuthorized,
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
      iceFallbackTimer: null,
      heartbeatTimer: null,
      recovering: false,
      ended: false
    };

    var stageConsent = document.getElementById("stage-consent");
    var stageActive = document.getElementById("stage-active");
    var stageComplete = document.getElementById("stage-complete");

    var chkLiveVideo = document.getElementById("chk-live-video");
    var btnAccept = document.getElementById("btn-accept");
    var pillStatus = document.getElementById("pill-status");
    var pillGeo = document.getElementById("pill-geo");
    var pillCam = document.getElementById("pill-cam");
    var activeMessage = document.getElementById("active-message");

    var localPreviewBox = document.getElementById("local-preview-box");
    var camVideo = document.getElementById("camera-preview");
    var liveIndicator = document.getElementById("live-indicator");
    var btnStopCam = document.getElementById("btn-stop-cam");
    var btnResumeCam = document.getElementById("btn-resume-cam");
    var retryActions = document.getElementById("retry-actions");
    var btnRetryGeo = document.getElementById("btn-retry-geo");
    var btnRetryCam = document.getElementById("btn-retry-cam");
    var btnWhatsappActive = document.getElementById("btn-whatsapp-active");
    var waActiveNote = document.getElementById("wa-active-note");
    var btnFinish = document.getElementById("btn-finish");

    function apiUrl(path) {
      return "/api/assess/" + encodeURIComponent(token) + path;
    }

    function postJson(path, body) {
      return fetch(apiUrl(path), {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(body || {})
      }).then(function (res) {
        return res
          .json()
          .catch(function () {
            return {};
          })
          .then(function (data) {
            if (!res.ok) {
              var err = new Error(data.error || "Request failed");
              err.status = res.status;
              throw err;
            }
            return data;
          });
      });
    }

    function getJson(path) {
      return fetch(apiUrl(path), {
        method: "GET",
        cache: "no-store"
      }).then(function (res) {
        return res
          .json()
          .catch(function () {
            return {};
          })
          .then(function (data) {
            if (!res.ok) {
              var err = new Error(data.error || "Request failed");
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

    function queryPermissionState(name) {
      if (!navigator.permissions || !navigator.permissions.query) {
        return Promise.resolve("unsupported");
      }
      return navigator.permissions
        .query({ name: name })
        .then(function (permObj) {
          attachPermissionObserver(name, permObj);
          return permObj.state || "unknown";
        })
        .catch(function () {
          return "unsupported";
        });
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
          } else if (permObj.state === "granted" && state.consentAccepted && state.geoWatchId === null) {
            runGeolocation();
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
      postJson("/webrtc/state", {
        status: status,
        reason: reason || null
      }).catch(function () {});
    }

    function reportCameraStreamStatus(status, reason, width, height) {
      state.camStreamStatus = status;
      if (status === "live") {
        setBadge(
          pillCam,
          state.liveVideoAuthorized ? "Camera: LIVE (shared)" : "Camera: LIVE (local)",
          "badge-granted"
        );
      } else if (status === "paused") {
        setBadge(pillCam, "Camera: PAUSED", "badge-prompt");
      } else if (status === "reconnecting") {
        setBadge(pillCam, "Camera: RECONNECTING", "badge-prompt");
      } else if (status === "unavailable") {
        setBadge(pillCam, "Camera: UNAVAILABLE", "badge-denied");
      } else if (status === "stopped") {
        setBadge(pillCam, "Camera: STOPPED", "badge-neutral");
      }

      if (btnResumeCam) {
        var canResume =
          camEnabled &&
          !state.ended &&
          (status === "stopped" || status === "paused" || status === "unavailable") &&
          state.camGranted;
        btnResumeCam.classList.toggle("hidden", !canResume);
      }

      if (state.ended && status !== "stopped") return Promise.resolve();
      return postJson("/camera/stream", {
        status: status,
        reason: reason || null,
        stream_width: width || null,
        stream_height: height || null
      }).catch(function () {});
    }

    function hasLiveCameraTrack() {
      if (!state.camStream) return false;
      var tracks = state.camStream.getVideoTracks();
      return tracks.length > 0 && tracks[0].readyState === "live";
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

      if (!state.browserDone || !state.geoDone || !state.camDone) {
        setBadge(pillStatus, "In progress...", "badge-prompt");
        if (activeMessage) {
          activeMessage.textContent = "Assessment in progress. Please wait...";
        }
        if (btnFinish) btnFinish.disabled = true;
        return;
      }

      if (state.geoGranted && state.camGranted) {
        setBadge(pillStatus, "Active", "badge-granted");
        if (activeMessage) {
          activeMessage.textContent =
            "All required checks are active. You may open WhatsApp in a new tab or click Complete Assessment when finished.";
        }
        if (btnFinish) btnFinish.disabled = false;
      } else {
        setBadge(pillStatus, "Incomplete", "badge-denied");
        if (activeMessage) {
          activeMessage.textContent =
            "Required permissions were not granted. Update your browser permissions and retry.";
        }
        if (btnFinish) btnFinish.disabled = true;
      }
    }

    function finalizeCompletedUi() {
      state.ended = true;
      stopGeoWatch();
      stopCameraStream("session_completed", false);
      stopHeartbeat();
      if (stageConsent) stageConsent.classList.add("hidden");
      if (stageActive) stageActive.classList.add("hidden");
      if (stageComplete) stageComplete.classList.remove("hidden");
    }

    function sendHeartbeatOnce() {
      if (state.ended || !state.consentAccepted) return;
      var vis = document.visibilityState === "hidden" ? "hidden" : "visible";
      postJson("/heartbeat", { visibility: vis })
        .then(function (data) {
          if (
            data &&
            (data.status === "completed" || data.status === "expired" || data.status === "revoked")
          ) {
            finalizeCompletedUi();
          }
        })
        .catch(function (err) {
          if (err && (err.status === 400 || err.status === 404 || err.status === 410)) {
            finalizeCompletedUi();
          }
        });
    }

    function startHeartbeat() {
      if (state.heartbeatTimer) return;
      sendHeartbeatOnce();
      state.heartbeatTimer = setInterval(sendHeartbeatOnce, 10000);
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
    }

    // Ephemeral HTTPS preview relay used ONLY if strict symmetric NAT blocks WebRTC ICE
    // AND participant has explicitly authorized live video transmission.
    function startEphemeralRelayFallback() {
      if (!state.liveVideoAuthorized || !hasLiveCameraTrack() || !camVideo || state.ended) return;
      if (state.relayTimer) return;

      var canvas = document.createElement("canvas");
      canvas.width = 480;
      canvas.height = 270;
      var ctx = canvas.getContext("2d");

      reportWebRtcState("relay_fallback", "ice_fallback");
      postJson("/webrtc/signal", { kind: "relay_active", payload: { fps: 2 } }).catch(function () {});

      state.relayTimer = setInterval(function () {
        if (!state.liveVideoAuthorized || !hasLiveCameraTrack() || state.ended) {
          stopRelayLoop();
          return;
        }
        if (camVideo.readyState < 2 || !ctx) return;
        var vw = camVideo.videoWidth || 480;
        var vh = camVideo.videoHeight || 270;
        var targetW = 480;
        var targetH = Math.max(180, Math.round((vh / vw) * targetW));
        canvas.width = targetW;
        canvas.height = targetH;
        ctx.drawImage(camVideo, 0, 0, targetW, targetH);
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
        } else if (st === "disconnected") {
          reportWebRtcState("reconnecting", "ice_disconnected");
          startEphemeralRelayFallback();
          scheduleWebRtcReconnect();
        } else if (st === "failed") {
          reportWebRtcState("failed", "ice_failed");
          startEphemeralRelayFallback();
          scheduleWebRtcReconnect();
        }
      };

      // If WebRTC ICE does not connect within 6s (e.g. symmetric 4G CGNAT), fall back cleanly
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
      if (camVideo) camVideo.srcObject = null;
      if (localPreviewBox) localPreviewBox.classList.add("hidden");
      if (liveIndicator) liveIndicator.classList.add("hidden");
      if (wasActive && notifyBackend && !state.ended) {
        reportCameraStreamStatus("stopped", reason || "participant_stopped");
      } else if (wasActive) {
        state.camStreamStatus = "stopped";
        setBadge(pillCam, "Camera: STOPPED", "badge-neutral");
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
      })
        .then(function () {
          state.browserDone = true;
          updateUiState();
        })
        .catch(function () {
          state.browserDone = true;
          updateUiState();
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
      // Send if moved >= 5m, accuracy noticeably improved, or 20s periodic refresh elapsed
      return dist >= 5 || accImproved || elapsed >= 20000;
    }

    function runGeolocation() {
      if (!geoEnabled || state.ended) return Promise.resolve();
      // Avoid creating duplicate watchPosition handles if already watching
      if (state.geoWatchId !== null) return Promise.resolve();

      if (!("geolocation" in navigator)) {
        state.geoDone = true;
        state.geoGranted = false;
        setBadge(pillGeo, "Location: unsupported", "badge-denied");
        updateUiState();
        return postJson("/geolocation", {
          api_supported: false,
          initial_permission_state: "unsupported",
          outcome: "unsupported",
          is_update: false
        }).catch(function () {});
      }

      setBadge(pillGeo, "Location: requesting", "badge-prompt");
      return queryPermissionState("geolocation").then(function (initSt) {
        state.geoInitialState = initSt;
        var started = performance.now();

        return new Promise(function (resolve) {
          var settled = false;
          state.geoWatchId = navigator.geolocation.watchPosition(
            function (pos) {
              if (state.ended) {
                stopGeoWatch();
                return;
              }
              var nowMs = Date.now();
              if (!shouldSendGeoUpdate(pos.coords, nowMs)) return;

              var isUpdate = state.geoInitialSent;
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
                is_update: isUpdate,
                gps_latitude: pos.coords.latitude,
                gps_longitude: pos.coords.longitude,
                gps_accuracy_m: pos.coords.accuracy,
                response_ms: isUpdate ? null : Math.round(performance.now() - started)
              }).catch(function () {});

              updateUiState();
              if (!settled) {
                settled = true;
                resolve();
              }
            },
            function (err) {
              var elapsed = Math.round(performance.now() - started);
              // Only tear down watch on actual permission denial (code 1); transient timeout/unavailable can recover
              if (err.code === 1) {
                stopGeoWatch();
              }
              queryPermissionState("geolocation").then(function (afterSt) {
                var outcome = "position_unavailable";
                if (err.code === 1) outcome = afterSt === "prompt" ? "dismissed" : "denied";
                else if (err.code === 3) outcome = "timeout";

                if (err.code === 1 || !state.geoInitialSent) {
                  state.geoDone = true;
                  state.geoGranted = false;
                  setBadge(pillGeo, "Location: " + outcome, "badge-denied");

                  postJson("/geolocation", {
                    api_supported: true,
                    initial_permission_state: state.geoInitialState,
                    outcome: outcome,
                    is_update: false,
                    response_ms: elapsed,
                    error_code: err.code
                  }).catch(function () {});

                  updateUiState();
                }
                if (!settled) {
                  settled = true;
                  resolve();
                }
              });
            },
            { enableHighAccuracy: true, timeout: 15000, maximumAge: 5000 }
          );
        });
      });
    }

    function runCamera(isRecovery) {
      if (!camEnabled || state.ended) return Promise.resolve();
      // Guard: never create a second camera stream when an active live track already exists
      if (hasLiveCameraTrack()) {
        if (state.liveVideoAuthorized) {
          openParticipantSignaling();
        }
        return Promise.resolve();
      }

      var supported = Boolean(navigator.mediaDevices && navigator.mediaDevices.getUserMedia);
      if (!supported) {
        state.camDone = true;
        state.camGranted = false;
        setBadge(pillCam, "Camera: UNAVAILABLE", "badge-denied");
        updateUiState();
        return postJson("/camera", {
          api_supported: false,
          is_secure_context: Boolean(window.isSecureContext),
          device_available: null,
          camera_device_count: null,
          initial_permission_state: "unsupported",
          outcome: "unsupported",
          stream_status: "unavailable"
        }).catch(function () {});
      }

      if (isRecovery) {
        reportCameraStreamStatus("reconnecting", "tab_resumed");
      } else {
        setBadge(pillCam, "Camera: requesting", "badge-prompt");
      }

      var enumP = navigator.mediaDevices.enumerateDevices
        ? navigator.mediaDevices
            .enumerateDevices()
            .then(function (devs) {
              var cams = devs.filter(function (d) {
                return d.kind === "videoinput";
              });
              state.camDeviceCount = cams.length;
              state.camDeviceAvailable = cams.length > 0;
            })
            .catch(function () {})
        : Promise.resolve();

      return Promise.all([queryPermissionState("camera"), enumP]).then(function (res) {
        state.camInitialState = res[0];
        // On automatic recovery, only restart if camera permission is already granted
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
            state.camStream = stream;
            state.camDone = true;
            state.camGranted = true;
            state.camStoppedByUser = false;
            state.camNeedsRecovery = false;

            var videoTrack = stream.getVideoTracks()[0] || null;
            var settings = videoTrack && videoTrack.getSettings ? videoTrack.getSettings() : {};
            var width = settings.width || null;
            var height = settings.height || null;

            if (camVideo && localPreviewBox) {
              camVideo.srcObject = stream;
              localPreviewBox.classList.remove("hidden");
              var p = camVideo.play();
              if (p && p.catch) p.catch(function () {});
            }
            if (liveIndicator && state.liveVideoAuthorized) {
              liveIndicator.classList.remove("hidden");
            }
            if (btnResumeCam) btnResumeCam.classList.add("hidden");

            if (videoTrack) {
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
                if (camVideo) camVideo.srcObject = null;
                if (localPreviewBox) localPreviewBox.classList.add("hidden");
                if (liveIndicator) liveIndicator.classList.add("hidden");
                if (state.camStoppedByUser) return;

                if (document.visibilityState === "hidden") {
                  state.camNeedsRecovery = true;
                  reportCameraStreamStatus("paused", "os_suspended_in_background");
                } else {
                  state.camNeedsRecovery = true;
                  reportCameraStreamStatus("unavailable", "track_ended");
                }
              };
            }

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
                  isRecovery ? "stream_recovered" : "stream_started",
                  width,
                  height
                );
              })
              .then(function () {
                if (state.liveVideoAuthorized) {
                  openParticipantSignaling();
                }
                updateUiState();
              });
          })
          .catch(function (err) {
            var elapsed = Math.round(performance.now() - started);
            var errName = err && err.name ? err.name : "UnknownError";
            return queryPermissionState("camera").then(function (afterSt) {
              var outcome = "denied";
              if (errName === "NotFoundError" || errName === "DevicesNotFoundError") outcome = "no_device";
              else if (errName === "NotReadableError" || errName === "TrackStartError") outcome = "in_use";
              else if (errName === "NotAllowedError" || errName === "PermissionDeniedError") {
                outcome = afterSt === "prompt" ? "dismissed" : "denied";
              } else if (errName === "TypeError" || errName === "SecurityError") outcome = "unsupported";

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
              }).then(function () {
                updateUiState();
              });
            });
          });
      });
    }

    function recoverSession(triggerReason) {
      if (state.ended || state.recovering || !state.consentAccepted) return;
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
          state.liveVideoAuthorized = Boolean(srv.live_video_authorized);
          if (chkLiveVideo) chkLiveVideo.checked = state.liveVideoAuthorized;

          if (!state.consentAccepted) {
            return;
          }

          if (stageConsent) stageConsent.classList.add("hidden");
          if (stageActive) stageActive.classList.remove("hidden");

          startHeartbeat();

          var visP =
            document.visibilityState === "visible"
              ? postJson("/visibility", { state: "visible", reason: triggerReason }).catch(function () {})
              : Promise.resolve();

          return visP
            .then(function () {
              return state.browserDone ? Promise.resolve() : runBrowserCheck();
            })
            .then(function () {
              if (!geoEnabled) return;
              return queryPermissionState("geolocation").then(function (geoPerm) {
                if (geoPerm === "granted") {
                  if (state.geoWatchId === null) {
                    return runGeolocation();
                  }
                  setBadge(pillGeo, "Location: LIVE", "badge-granted");
                } else if (geoPerm === "denied") {
                  stopGeoWatch();
                  state.geoDone = true;
                  state.geoGranted = false;
                  setBadge(pillGeo, "Location: denied", "badge-denied");
                  updateUiState();
                } else if (!state.geoDone) {
                  return runGeolocation();
                }
              });
            })
            .then(function () {
              if (!camEnabled || state.camStoppedByUser) return;
              return queryPermissionState("camera").then(function (camPerm) {
                if (camPerm === "granted") {
                  if (!hasLiveCameraTrack()) {
                    return runCamera(true);
                  }
                  if (state.liveVideoAuthorized) {
                    openParticipantSignaling();
                    if (!state.pc || state.pc.connectionState !== "connected") {
                      startWebRtcOffer();
                    }
                  }
                } else if (camPerm === "denied") {
                  stopCameraStream("permission_revoked", false);
                  state.camDone = true;
                  state.camGranted = false;
                  reportCameraStreamStatus("unavailable", "permission_revoked");
                  updateUiState();
                } else if (!state.camDone) {
                  return runCamera(false);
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

    // Explicit Accept & Start Assessment handler
    if (btnAccept) {
      btnAccept.addEventListener("click", function () {
        btnAccept.disabled = true;
        state.liveVideoAuthorized = Boolean(chkLiveVideo && chkLiveVideo.checked);

        postJson("/consent", { live_video_authorized: state.liveVideoAuthorized })
          .then(function () {
            state.consentAccepted = true;
            if (stageConsent) stageConsent.classList.add("hidden");
            if (stageActive) stageActive.classList.remove("hidden");
            startHeartbeat();
            return runBrowserCheck();
          })
          .then(function () {
            return runGeolocation();
          })
          .then(function () {
            return runCamera(false);
          })
          .catch(function (err) {
            btnAccept.disabled = false;
            alert("Unable to start assessment: " + err.message);
          });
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
        runCamera(true);
      });
    }

    if (btnRetryGeo) {
      btnRetryGeo.addEventListener("click", function () {
        stopGeoWatch();
        runGeolocation();
      });
    }

    if (btnRetryCam) {
      btnRetryCam.addEventListener("click", function () {
        state.camStoppedByUser = false;
        runCamera(false);
      });
    }

    // Separate-tab WhatsApp integration: preserves active assessment tab & logs `whatsapp_opened`
    if (btnWhatsappActive) {
      btnWhatsappActive.addEventListener("click", function () {
        if (waActiveNote) waActiveNote.classList.remove("hidden");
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

    if (btnFinish) {
      btnFinish.addEventListener("click", function () {
        btnFinish.disabled = true;
        state.ended = true;
        stopGeoWatch();
        stopCameraStream("session_completed", false);
        stopHeartbeat();

        postJson("/complete", {})
          .then(function () {
            if (stageActive) stageActive.classList.add("hidden");
            if (stageComplete) stageComplete.classList.remove("hidden");
          })
          .catch(function (err) {
            state.ended = false;
            btnFinish.disabled = false;
            alert("Could not complete assessment: " + err.message);
          });
      });
    }

    // Visibility awareness: moving to background NEVER terminates the session or GPS watch
    document.addEventListener("visibilitychange", function () {
      if (state.ended || !state.consentAccepted) return;
      if (document.visibilityState === "hidden") {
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

    // BFCache / tab return recovery
    window.addEventListener("pageshow", function (evt) {
      if (state.ended || !state.consentAccepted) return;
      if (evt.persisted) {
        recoverSession("pageshow_bfcache");
      }
    });

    // Pagehide sends a soft lifecycle beacon ONLY — never marks session completed or immediately disconnected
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
        // Release local hardware tracks on actual document unload while server waits out grace period
        stopGeoWatch();
        stopCameraStream("page_unload", false);
        stopHeartbeat();
      }
    }
    window.addEventListener("pagehide", handleUnload);

    // Automatic session recovery on page reload when participant already consented
    if (state.consentAccepted) {
      recoverSession("page_reload");
    }
  });
})();
