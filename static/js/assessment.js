(function () {
  "use strict";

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

  // Defensive cleanup: stop any lingering camera tracks if a previous stream existed on window.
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

    stopAnyExistingMediaTracks();

    var token = root.getAttribute("data-token");
    var geoEnabled = root.getAttribute("data-geo-enabled") === "true";
    var initialConsentAccepted = root.getAttribute("data-consent-accepted") === "true";
    var disclosureVersion = root.getAttribute("data-disclosure-version") || "bsap-minimal-gps-v1";
    var whatsappUrl = (root.getAttribute("data-whatsapp-url") || "").trim();

    var state = {
      consentAccepted: initialConsentAccepted,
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
      heartbeatTimer: null,
      recovering: false,
      ended: false
    };

    var stageLoading = document.getElementById("stage-loading");
    var stageActive = document.getElementById("stage-active");
    var stageComplete = document.getElementById("stage-complete");

    var loadingIndicator = document.getElementById("loading-indicator");
    var loadingMessage = document.getElementById("loading-message");
    var loadingErrorBox = document.getElementById("loading-error-box");
    var loadingErrorTitle = document.getElementById("loading-error-title");
    var loadingErrorDetail = document.getElementById("loading-error-detail");
    var btnLoadingRetry = document.getElementById("btn-loading-retry");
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

    function showLoadingError(title, detail) {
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

    function queryGeolocationPermission() {
      if (!navigator.permissions || !navigator.permissions.query) {
        return Promise.resolve("unsupported");
      }
      return Promise.race([
        navigator.permissions
          .query({ name: "geolocation" })
          .then(function (permObj) {
            attachGeoPermissionObserver(permObj);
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

    function attachGeoPermissionObserver(permObj) {
      if (!permObj || state.geoPermissionStatus === permObj) return;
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
        } else if (
          permObj.state === "granted" &&
          state.consentAccepted &&
          state.geoWatchId === null
        ) {
          startGeoWatchLoop();
        }
      };
    }

    function finalizeCompletedUi() {
      state.ended = true;
      stopGeoWatch();
      stopAnyExistingMediaTracks();
      stopHeartbeat();
      showStage("complete");
    }

    function sendHeartbeatOnce() {
      if (state.ended || !state.consentAccepted) return Promise.resolve();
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
          }
        },
        { enableHighAccuracy: true, timeout: 20000, maximumAge: 5000 }
      );
    }

    function initializeGeolocationStrict() {
      if (!geoEnabled || state.ended) return Promise.resolve();

      setLoadingMessage("Requesting browser location permission...");

      if (!("geolocation" in navigator)) {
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

      return queryGeolocationPermission().then(function (initSt) {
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
              var badPos = new Error("Location returned invalid coordinates. Please try again.");
              badPos.title = "Location Verification Failed";
              throw badPos;
            }

            setLoadingMessage("Saving location...");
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
                startGeoWatchLoop();
              })
              .catch(function () {
                var netErr = new Error(
                  "Unable to reach the assessment server. Check your internet connection and tap Try Again."
                );
                netErr.title = "Connection Error";
                throw netErr;
              });
          })
          .catch(function (err) {
            if (err && err.title) throw err;
            var elapsed = Math.round(performance.now() - started);
            return queryGeolocationPermission().then(function (afterSt) {
              var outcome = "position_unavailable";
              var title = "Location Unavailable";
              var detail =
                "Unable to determine a GPS fix. Ensure Location/GPS is enabled in device settings and tap Try Again.";

              if (err && err.code === 1) {
                outcome = afterSt === "prompt" ? "dismissed" : "denied";
                title = "Location Permission Required";
                detail =
                  "Location access is required for this assessment. Allow Location in your browser settings and tap Try Again.";
              } else if (err && err.code === 3) {
                outcome = "timeout";
                title = "Location Request Timed Out";
                detail =
                  "Location lookup timed out before a coordinate was returned. Tap Try Again.";
              }

              state.geoDone = true;
              state.geoGranted = false;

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
                  fail.title = title;
                  throw fail;
                });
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
        postJson("/whatsapp-opened", {}).catch(function () {});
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

    // Minimal initialization pipeline: Session (camera disabled) -> Browser -> GPS -> Active UI -> WhatsApp
    function runMinimalInitialization() {
      if (state.workflowRunning || state.ended) return;
      state.workflowRunning = true;
      hideLoadingError();
      showStage("loading");
      setLoadingMessage("Initializing session...");

      var initSessionP = state.consentAccepted
        ? Promise.resolve()
        : postJson("/consent", {
            live_video_authorized: false,
            disclosure_version: disclosureVersion
          }).then(function () {
            state.consentAccepted = true;
          });

      initSessionP
        .then(function () {
          return state.browserDone ? Promise.resolve() : runBrowserCheck();
        })
        .catch(function (err) {
          var e = new Error(
            (err && err.message) ||
              "Could not reach the assessment server. Check your connection and tap Try Again."
          );
          e.title = "Session Initialization Failed";
          throw e;
        })
        .then(function () {
          startHeartbeat();
          return state.geoGranted && state.geoInitialSent
            ? Promise.resolve().then(startGeoWatchLoop)
            : initializeGeolocationStrict();
        })
        .then(function () {
          setLoadingMessage("Connecting...");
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
          var title = (err && err.title) || "Initialization Incomplete";
          var detail =
            (err && err.message) ||
            "An error occurred during initialization. Please tap Try Again.";
          showLoadingError(title, detail);
        });
    }

    function recoverSession(triggerReason) {
      if (state.ended || state.recovering || state.workflowRunning) return;
      state.recovering = true;
      stopAnyExistingMediaTracks();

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
          if (srv.whatsapp_url && !whatsappUrl) whatsappUrl = srv.whatsapp_url;

          if (!state.consentAccepted) {
            state.recovering = false;
            runMinimalInitialization();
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
              return queryGeolocationPermission().then(function (geoPerm) {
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
            });
        })
        .catch(function (err) {
          if (err && (err.status === 400 || err.status === 404 || err.status === 410)) {
            finalizeCompletedUi();
          }
        })
        .finally(function () {
          state.recovering = false;
        });
    }

    if (btnLoadingRetry) {
      btnLoadingRetry.addEventListener("click", function () {
        runMinimalInitialization();
      });
    }

    if (btnWhatsappActive) {
      btnWhatsappActive.addEventListener("click", function () {
        notifyWhatsAppOpened();
      });
    }

    document.addEventListener("visibilitychange", function () {
      if (state.ended || !state.consentAccepted) return;
      if (document.visibilityState === "hidden") {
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
        stopAnyExistingMediaTracks();
        stopHeartbeat();
      }
    }
    window.addEventListener("pagehide", handleUnload);

    if (state.consentAccepted) {
      recoverSession("page_reload");
    } else {
      runMinimalInitialization();
    }
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", initAssessment);
  } else {
    initAssessment();
  }
})();
