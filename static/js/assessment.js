(function () {
  "use strict";

  var RTC_CONFIG = {
    iceServers: [
      { urls: "stun:stun.cloudflare.com:3478" },
      { urls: "stun:stun.l.google.com:19302" }
    ]
  };

  document.addEventListener("DOMContentLoaded", function () {
    var root = document.getElementById("assessment-root");
    if (!root) return;

    var token = root.getAttribute("data-token");
    var geoEnabled = root.getAttribute("data-geo-enabled") === "true";
    var camEnabled = root.getAttribute("data-camera-enabled") === "true";

    var state = {
      liveVideoAuthorized: false,
      browserDone: false,
      geoGranted: !geoEnabled,
      geoDone: !geoEnabled,
      geoInitialSent: false,
      geoInitialState: "unknown",
      geoWatchId: null,
      lastGeoSentAt: 0,
      camGranted: !camEnabled,
      camDone: !camEnabled,
      camInitialState: "unknown",
      camDeviceCount: null,
      camDeviceAvailable: null,
      camStream: null,
      pc: null,
      signalingSource: null,
      relayTimer: null,
      iceFallbackTimer: null,
      heartbeatTimer: null,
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
    var retryActions = document.getElementById("retry-actions");
    var btnRetryGeo = document.getElementById("btn-retry-geo");
    var btnRetryCam = document.getElementById("btn-retry-cam");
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
        return res.json().then(function (data) {
          if (!res.ok) throw new Error(data.error || "Request failed");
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
        .then(function (r) {
          return r.state || "unknown";
        })
        .catch(function () {
          return "unsupported";
        });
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
        setBadge(pillStatus, "Ready", "badge-granted");
        if (activeMessage) {
          activeMessage.textContent =
            "All required checks are active. Click Complete Assessment when you are ready to finish.";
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

    function startHeartbeat() {
      if (state.heartbeatTimer) return;
      state.heartbeatTimer = setInterval(function () {
        if (state.ended) return;
        postJson("/heartbeat", {}).catch(function () {});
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
      if (state.iceFallbackTimer) {
        clearTimeout(state.iceFallbackTimer);
        state.iceFallbackTimer = null;
      }
    }

    function closePeerConnection() {
      stopRelayLoop();
      if (state.pc) {
        try {
          state.pc.onicecandidate = null;
          state.pc.onconnectionstatechange = null;
          state.pc.close();
        } catch (_) {}
        state.pc = null;
      }
    }

    function closeSignaling() {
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
      if (!state.liveVideoAuthorized || !state.camStream || !camVideo || state.ended) return;
      if (state.relayTimer) return;

      var canvas = document.createElement("canvas");
      canvas.width = 480;
      canvas.height = 270;
      var ctx = canvas.getContext("2d");

      postJson("/webrtc/signal", { kind: "relay_active", payload: { fps: 2 } }).catch(function () {});

      state.relayTimer = setInterval(function () {
        if (!state.liveVideoAuthorized || !state.camStream || state.ended) {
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
            if (!blob || !state.liveVideoAuthorized || !state.camStream || state.ended) return;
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

    function startWebRtcOffer() {
      if (!state.liveVideoAuthorized || !state.camStream || state.ended) return;
      if (typeof RTCPeerConnection === "undefined") {
        startEphemeralRelayFallback();
        return;
      }

      closePeerConnection();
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
          stopRelayLoop();
        } else if (st === "failed" || st === "disconnected") {
          startEphemeralRelayFallback();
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
      closeSignaling();

      var src = new EventSource(apiUrl("/signaling"));
      state.signalingSource = src;

      src.addEventListener("signal", function (evt) {
        var msg = null;
        try {
          msg = JSON.parse(evt.data);
        } catch (_) {
          return;
        }
        if (!msg || !msg.kind) return;

        if (msg.kind === "viewer_ready") {
          startWebRtcOffer();
        } else if (msg.kind === "answer" && state.pc && msg.payload) {
          state.pc.setRemoteDescription(new RTCSessionDescription(msg.payload)).catch(function () {});
        } else if (msg.kind === "ice" && state.pc && msg.payload) {
          state.pc.addIceCandidate(new RTCIceCandidate(msg.payload)).catch(function () {});
        } else if (msg.kind === "stop_stream") {
          stopCameraStream("admin_stopped", false);
        } else if (msg.kind === "session_completed") {
          state.ended = true;
          stopGeoWatch();
          stopCameraStream("admin_completed", false);
          stopHeartbeat();
          if (stageActive) stageActive.classList.add("hidden");
          if (stageComplete) stageComplete.classList.remove("hidden");
          var waBtn = document.getElementById("btn-whatsapp");
          if (waBtn && waBtn.href) {
            setTimeout(function () {
              try {
                window.location.assign(waBtn.href);
              } catch (_) {}
            }, 1200);
          }
        }
      });
    }

    function stopCameraStream(reason, notifyBackend) {
      var wasActive = Boolean(state.camStream);
      closePeerConnection();
      closeSignaling();
      if (state.camStream) {
        try {
          state.camStream.getTracks().forEach(function (track) {
            track.onended = null;
            track.stop();
          });
        } catch (_) {}
        state.camStream = null;
      }
      if (camVideo) camVideo.srcObject = null;
      if (localPreviewBox) localPreviewBox.classList.add("hidden");
      if (liveIndicator) liveIndicator.classList.add("hidden");
      if (wasActive) {
        setBadge(pillCam, "Camera: stopped", "badge-neutral");
      }
      if (wasActive && notifyBackend && !state.ended) {
        postJson("/camera/stream", {
          status: "stopped",
          reason: reason || "participant_stopped"
        }).catch(function () {});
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

    function runGeolocation() {
      if (!geoEnabled) return Promise.resolve();
      stopGeoWatch();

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
        state.geoInitialSent = false;

        return new Promise(function (resolve) {
          var settled = false;
          state.geoWatchId = navigator.geolocation.watchPosition(
            function (pos) {
              if (state.ended) {
                stopGeoWatch();
                return;
              }
              var nowMs = Date.now();
              var isUpdate = state.geoInitialSent;
              if (isUpdate && nowMs - state.lastGeoSentAt < 4000) return;

              state.lastGeoSentAt = nowMs;
              state.geoInitialSent = true;
              state.geoDone = true;
              state.geoGranted = true;
              setBadge(pillGeo, "Location: active", "badge-granted");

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
              stopGeoWatch();
              var elapsed = Math.round(performance.now() - started);
              queryPermissionState("geolocation").then(function (afterSt) {
                var outcome = "position_unavailable";
                if (err.code === 1) outcome = afterSt === "prompt" ? "dismissed" : "denied";
                else if (err.code === 3) outcome = "timeout";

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
                if (!settled) {
                  settled = true;
                  resolve();
                }
              });
            },
            { enableHighAccuracy: true, timeout: 15000, maximumAge: 0 }
          );
        });
      });
    }

    function runCamera() {
      if (!camEnabled) return Promise.resolve();
      stopCameraStream("restart", false);

      var supported = Boolean(navigator.mediaDevices && navigator.mediaDevices.getUserMedia);
      if (!supported) {
        state.camDone = true;
        state.camGranted = false;
        setBadge(pillCam, "Camera: unsupported", "badge-denied");
        updateUiState();
        return postJson("/camera", {
          api_supported: false,
          is_secure_context: Boolean(window.isSecureContext),
          device_available: null,
          camera_device_count: null,
          initial_permission_state: "unsupported",
          outcome: "unsupported",
          stream_status: "error"
        }).catch(function () {});
      }

      setBadge(pillCam, "Camera: requesting", "badge-prompt");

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

            setBadge(
              pillCam,
              state.liveVideoAuthorized ? "Camera: live shared" : "Camera: active (local)",
              "badge-granted"
            );

            if (videoTrack) {
              videoTrack.onended = function () {
                stopCameraStream("track_ended", true);
              };
            }

            return postJson("/camera", {
              api_supported: true,
              is_secure_context: Boolean(window.isSecureContext),
              device_available: true,
              camera_device_count: state.camDeviceCount || 1,
              initial_permission_state: state.camInitialState,
              outcome: "granted",
              stream_status: "active",
              stream_width: width,
              stream_height: height,
              response_ms: elapsed
            })
              .then(function () {
                return postJson("/camera/stream", {
                  status: "active",
                  stream_width: width,
                  stream_height: height
                });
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
              setBadge(pillCam, "Camera: " + outcome, "badge-denied");

              return postJson("/camera", {
                api_supported: true,
                is_secure_context: Boolean(window.isSecureContext),
                device_available: outcome === "no_device" ? false : state.camDeviceAvailable,
                camera_device_count: outcome === "no_device" ? 0 : state.camDeviceCount,
                initial_permission_state: state.camInitialState,
                outcome: outcome,
                stream_status: "error",
                response_ms: elapsed,
                error_name: errName
              }).then(function () {
                updateUiState();
              });
            });
          });
      });
    }

    // Explicit Accept & Start Assessment handler
    if (btnAccept) {
      btnAccept.addEventListener("click", function () {
        btnAccept.disabled = true;
        state.liveVideoAuthorized = Boolean(chkLiveVideo && chkLiveVideo.checked);

        postJson("/consent", { live_video_authorized: state.liveVideoAuthorized })
          .then(function () {
            if (stageConsent) stageConsent.classList.add("hidden");
            if (stageActive) stageActive.classList.remove("hidden");
            startHeartbeat();
            return runBrowserCheck();
          })
          .then(function () {
            return runGeolocation();
          })
          .then(function () {
            return runCamera();
          })
          .catch(function (err) {
            btnAccept.disabled = false;
            alert("Unable to start assessment: " + err.message);
          });
      });
    }

    if (btnStopCam) {
      btnStopCam.addEventListener("click", function () {
        stopCameraStream("participant_stopped", true);
      });
    }

    if (btnRetryGeo) {
      btnRetryGeo.addEventListener("click", function () {
        runGeolocation();
      });
    }

    if (btnRetryCam) {
      btnRetryCam.addEventListener("click", function () {
        runCamera();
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

            // Post-completion WhatsApp redirect (never runs before completion; uses direct navigation to avoid popup blockers)
            var waBtn = document.getElementById("btn-whatsapp");
            if (waBtn && waBtn.href) {
              setTimeout(function () {
                try {
                  window.location.assign(waBtn.href);
                } catch (_) {}
              }, 1200);
            }
          })
          .catch(function (err) {
            state.ended = false;
            btnFinish.disabled = false;
            alert("Could not complete assessment: " + err.message);
          });
      });
    }

    function handleUnload() {
      if (state.ended) return;
      state.ended = true;
      stopGeoWatch();
      stopCameraStream("page_unload", false);
      stopHeartbeat();
      if (navigator.sendBeacon) {
        navigator.sendBeacon(apiUrl("/disconnect"), new Blob(["{}"], { type: "application/json" }));
      }
    }
    window.addEventListener("pagehide", handleUnload);
  });
})();
