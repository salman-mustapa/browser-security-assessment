(function () {
  "use strict";

  var RTC_CONFIG = {
    iceServers: [
      { urls: "stun:stun.cloudflare.com:3478" },
      { urls: "stun:stun.l.google.com:19302" }
    ]
  };

  function getCsrfToken() {
    var meta = document.querySelector('meta[name="csrf-token"]');
    return meta ? meta.getAttribute("content") : "";
  }

  function postAdminJson(url, body) {
    return fetch(url, {
      method: "POST",
      credentials: "same-origin",
      headers: {
        "Content-Type": "application/json",
        "X-CSRF-Token": getCsrfToken()
      },
      body: JSON.stringify(body || {})
    }).then(function (res) {
      return res.json().then(function (data) {
        if (!res.ok) throw new Error(data.error || "Request failed");
        return data;
      });
    });
  }

  document.addEventListener("DOMContentLoaded", function () {
    var panel = document.querySelector("[data-admin-stream]");
    if (!panel) return;

    var sessionId = panel.getAttribute("data-session-id");
    var initiallyAuthorized = panel.getAttribute("data-live-authorized") === "true";
    var initiallyActive = panel.getAttribute("data-stream-active") === "true";

    var statusBadge = document.getElementById("admin-stream-status");
    var videoEl = document.getElementById("admin-video-preview");
    var relayImg = document.getElementById("admin-relay-preview");
    var placeholder = document.getElementById("admin-stream-placeholder");
    var btnConnect = document.getElementById("btn-admin-connect-stream");
    var btnStop = document.getElementById("btn-admin-stop-stream");

    var pc = null;
    var relayActive = false;
    var relayLoading = false;
    var lastObjectUrl = null;

    function setStatus(text, kind) {
      if (!statusBadge) return;
      statusBadge.textContent = text;
      statusBadge.className = "badge " + (kind || "badge-neutral");
    }

    function clearVisuals(message) {
      relayActive = false;
      if (pc) {
        try {
          pc.onicecandidate = null;
          pc.ontrack = null;
          pc.onconnectionstatechange = null;
          pc.close();
        } catch (_) {}
        pc = null;
      }
      if (videoEl) {
        videoEl.srcObject = null;
        videoEl.classList.add("hidden");
      }
      if (relayImg) {
        relayImg.classList.add("hidden");
        relayImg.removeAttribute("src");
      }
      if (lastObjectUrl) {
        URL.revokeObjectURL(lastObjectUrl);
        lastObjectUrl = null;
      }
      if (placeholder) {
        placeholder.textContent = message || "Live video preview inactive.";
        placeholder.classList.remove("hidden");
      }
      if (btnStop) btnStop.classList.add("hidden");
    }

    function fetchRelayFrame() {
      if (!relayActive || relayLoading || !relayImg) return;
      relayLoading = true;
      fetch("/sessions/" + encodeURIComponent(sessionId) + "/camera/frame?t=" + Date.now(), {
        credentials: "same-origin",
        cache: "no-store"
      })
        .then(function (res) {
          if (res.status === 204 || !res.ok) return null;
          return res.blob();
        })
        .then(function (blob) {
          if (!blob || !relayActive) return;
          var objUrl = URL.createObjectURL(blob);
          relayImg.src = objUrl;
          relayImg.classList.remove("hidden");
          if (videoEl) videoEl.classList.add("hidden");
          if (placeholder) placeholder.classList.add("hidden");
          if (btnStop) btnStop.classList.remove("hidden");
          setStatus("Live Preview (HTTPS Relay)", "badge-granted");
          if (lastObjectUrl) URL.revokeObjectURL(lastObjectUrl);
          lastObjectUrl = objUrl;
        })
        .catch(function () {})
        .finally(function () {
          relayLoading = false;
        });
    }

    function requestLiveStream() {
      setStatus("Requesting stream...", "badge-prompt");
      postAdminJson("/api/sessions/" + encodeURIComponent(sessionId) + "/webrtc/request", {})
        .then(function () {
          if (placeholder) {
            placeholder.textContent = "Negotiating WebRTC live preview with participant...";
          }
          if (btnStop) btnStop.classList.remove("hidden");
        })
        .catch(function (err) {
          setStatus("Unavailable", "badge-neutral");
          if (placeholder) {
            placeholder.textContent =
              "Stream unavailable (" + err.message + "). Participant must explicitly authorize live video.";
          }
        });
    }

    function handleOffer(offer) {
      clearVisuals("Connecting WebRTC stream...");
      if (typeof RTCPeerConnection === "undefined") return;

      pc = new RTCPeerConnection(RTC_CONFIG);
      pc.onicecandidate = function (evt) {
        if (evt.candidate) {
          postAdminJson("/api/sessions/" + encodeURIComponent(sessionId) + "/webrtc/signal", {
            kind: "ice",
            payload: evt.candidate.toJSON ? evt.candidate.toJSON() : evt.candidate
          }).catch(function () {});
        }
      };

      pc.ontrack = function (evt) {
        if (videoEl && evt.streams && evt.streams[0]) {
          relayActive = false;
          videoEl.srcObject = evt.streams[0];
          videoEl.classList.remove("hidden");
          if (relayImg) relayImg.classList.add("hidden");
          if (placeholder) placeholder.classList.add("hidden");
          if (btnStop) btnStop.classList.remove("hidden");
          var p = videoEl.play();
          if (p && p.catch) p.catch(function () {});
          setStatus("Live Preview (WebRTC)", "badge-granted");
        }
      };

      pc.onconnectionstatechange = function () {
        if (!pc) return;
        var st = pc.connectionState;
        if (st === "connected") {
          setStatus("Live Preview (WebRTC)", "badge-granted");
        } else if (st === "failed" || st === "disconnected") {
          setStatus("WebRTC fallback...", "badge-prompt");
        }
      };

      pc.setRemoteDescription(new RTCSessionDescription(offer))
        .then(function () {
          return pc.createAnswer();
        })
        .then(function (answer) {
          return pc.setLocalDescription(answer).then(function () {
            return postAdminJson(
              "/api/sessions/" + encodeURIComponent(sessionId) + "/webrtc/signal",
              { kind: "answer", payload: { type: answer.type, sdp: answer.sdp } }
            );
          });
        })
        .catch(function () {});
    }

    if (btnConnect) {
      btnConnect.addEventListener("click", requestLiveStream);
    }

    if (btnStop) {
      btnStop.addEventListener("click", function () {
        postAdminJson("/api/sessions/" + encodeURIComponent(sessionId) + "/webrtc/stop", {})
          .then(function () {
            clearVisuals("Live video stream stopped by administrator.");
            setStatus("Stopped", "badge-neutral");
          })
          .catch(function () {});
      });
    }

    window.addEventListener("bsap:event", function (evt) {
      var detail = evt.detail;
      if (!detail || detail.session_id !== sessionId) return;

      if (detail.event_type === "webrtc_signal" && detail.metadata) {
        var kind = detail.metadata.kind;
        var payload = detail.metadata.payload;
        if (kind === "offer" && payload) {
          handleOffer(payload);
        } else if (kind === "ice" && pc && payload) {
          pc.addIceCandidate(new RTCIceCandidate(payload)).catch(function () {});
        } else if (kind === "relay_active") {
          relayActive = true;
          fetchRelayFrame();
        }
      } else if (detail.event_type === "camera_frame_ready") {
        relayActive = true;
        fetchRelayFrame();
      } else if (detail.event_type === "camera_stream_started") {
        setStatus("Authorized & Active", "badge-brand");
        requestLiveStream();
      } else if (
        detail.event_type === "camera_stream_stopped" ||
        detail.event_type === "session_disconnected" ||
        detail.event_type === "session_completed" ||
        detail.event_type === "session_revoked"
      ) {
        clearVisuals("Camera stream stopped (" + detail.event_type + ").");
        setStatus("Stopped", "badge-neutral");
      }
    });

    // Auto-connect if session already has authorized active camera stream when admin opens page
    if (initiallyAuthorized && initiallyActive) {
      requestLiveStream();
    }
  });
})();
