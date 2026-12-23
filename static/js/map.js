(function () {
  "use strict";

  function escapeHtml(str) {
    if (!str) return "";
    return String(str)
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;")
      .replace(/'/g, "&#39;");
  }

  function formatWita(iso) {
    if (!iso) return "";
    try {
      return (
        new Intl.DateTimeFormat("en-GB", {
          timeZone: "Asia/Makassar",
          day: "2-digit",
          month: "short",
          year: "numeric",
          hour: "2-digit",
          minute: "2-digit",
          second: "2-digit",
          hour12: false
        }).format(new Date(iso)) + " WITA"
      );
    } catch (_) {
      return iso;
    }
  }

  function initMapElement(el) {
    if (typeof L === "undefined") return;

    var configuredUrl =
      el.getAttribute("data-tile-url") ||
      "https://tile.openstreetmap.org/{z}/{x}/{y}.png";
    var apiUrl = el.getAttribute("data-api-url");
    var inlinePointsRaw = el.getAttribute("data-inline-points");
    var sseSessionFilter = el.getAttribute("data-sse-session") || "";
    var isSingleSession = el.getAttribute("data-single-session") === "true";

    var map = L.map(el, {
      center: [-2.5, 118.0],
      zoom: 5,
      zoomControl: true,
      scrollWheelZoom: true,
      doubleClickZoom: true,
      touchZoom: true,
      boxZoom: true
    });

    var osmLayer = L.tileLayer("https://tile.openstreetmap.org/{z}/{x}/{y}.png", {
      maxZoom: 19,
      attribution: "&copy; OpenStreetMap contributors"
    });

    var esriStreetLayer = L.tileLayer(
      "https://server.arcgisonline.com/ArcGIS/rest/services/World_Street_Map/MapServer/tile/{z}/{y}/{x}",
      {
        maxZoom: 19,
        attribution: "Tiles &copy; Esri"
      }
    );

    var esriSatelliteLayer = L.tileLayer(
      "https://server.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer/tile/{z}/{y}/{x}",
      {
        maxZoom: 19,
        attribution: "Tiles &copy; Esri &mdash; World Imagery"
      }
    );

    var baseLayers = {
      "OpenStreetMap": osmLayer,
      "Esri Street": esriStreetLayer,
      "Esri Satellite": esriSatelliteLayer
    };

    if (configuredUrl.indexOf("World_Imagery") !== -1) {
      esriSatelliteLayer.addTo(map);
    } else if (configuredUrl.indexOf("arcgisonline.com") !== -1) {
      esriStreetLayer.addTo(map);
    } else if (
      configuredUrl.indexOf("openstreetmap.org") !== -1 ||
      configuredUrl.indexOf("cartocdn.com") !== -1
    ) {
      osmLayer.addTo(map);
    } else {
      var customOpts = { maxZoom: 19, attribution: "&copy; Map Contributors" };
      if (configuredUrl.indexOf("{s}") !== -1) customOpts.subdomains = "abcd";
      var customLayer = L.tileLayer(configuredUrl, customOpts).addTo(map);
      baseLayers["Custom Map"] = customLayer;
    }

    L.control.layers(baseLayers, null, { position: "topright", collapsed: true }).addTo(map);

    var ipLayer = L.layerGroup().addTo(map);
    var historyLayer = L.layerGroup().addTo(map);
    var gpsLayer = L.layerGroup().addTo(map);

    var countEl = document.querySelector('[data-map-counts="' + el.id + '"]');
    var toggleIp = document.querySelector('[data-map-toggle-ip="' + el.id + '"]');
    var toggleGps = document.querySelector('[data-map-toggle-gps="' + el.id + '"]');
    var recenterBtn = document.querySelector('[data-map-recenter="' + el.id + '"]');

    var hasCentered = false;
    var userInteracted = false;
    var lastBounds = [];
    var latestGpsLatLng = null;

    map.on("dragstart zoomstart", function () {
      if (hasCentered) {
        userInteracted = true;
      }
    });

    if (toggleIp) {
      toggleIp.addEventListener("change", function () {
        if (toggleIp.checked) map.addLayer(ipLayer);
        else map.removeLayer(ipLayer);
      });
    }
    if (toggleGps) {
      toggleGps.addEventListener("change", function () {
        if (toggleGps.checked) {
          map.addLayer(historyLayer);
          map.addLayer(gpsLayer);
        } else {
          map.removeLayer(historyLayer);
          map.removeLayer(gpsLayer);
        }
      });
    }
    if (recenterBtn) {
      recenterBtn.addEventListener("click", function () {
        userInteracted = false;
        fitViewport(true);
      });
    }

    function fitViewport(force) {
      if (!force && userInteracted) return;
      if (isSingleSession && latestGpsLatLng) {
        var targetZoom = hasCentered && !force ? map.getZoom() : 16;
        map.setView(latestGpsLatLng, Math.max(targetZoom, 14), { animate: true });
        hasCentered = true;
        return;
      }
      if (lastBounds.length === 1) {
        var z = isSingleSession ? 15 : 12;
        map.setView(lastBounds[0], hasCentered && !force ? map.getZoom() : z, { animate: true });
        hasCentered = true;
      } else if (lastBounds.length > 1) {
        map.fitBounds(lastBounds, { padding: [36, 36], maxZoom: isSingleSession ? 16 : 13 });
        hasCentered = true;
      }
    }

    function renderPoints(points) {
      ipLayer.clearLayers();
      historyLayer.clearLayers();
      gpsLayer.clearLayers();

      var bounds = [];
      var historyCoords = [];
      var ipCount = 0;
      var gpsCount = 0;
      var gpsLatest = null;
      var latestLabel = "";

      (points || []).forEach(function (pt) {
        if (typeof pt.latitude !== "number" || typeof pt.longitude !== "number") return;
        var latLng = [pt.latitude, pt.longitude];
        var witaTime = formatWita(pt.recorded_at);

        if (pt.source === "browser_gps_history") {
          historyCoords.push(latLng);
          L.circleMarker(latLng, {
            radius: 4,
            color: "#1D4ED8",
            fillColor: "#60A5FA",
            fillOpacity: 0.75,
            weight: 1.5
          })
            .bindPopup(
              '<div class="text-xs leading-relaxed">' +
                '<div class="font-semibold text-slate-900">Location History</div>' +
                '<div class="font-mono text-[11px] text-slate-600">' +
                pt.latitude.toFixed(6) + ", " + pt.longitude.toFixed(6) +
                "</div>" +
                (typeof pt.accuracy_m === "number"
                  ? '<div class="text-[11px] text-slate-500">Accuracy: ±' + Math.round(pt.accuracy_m) + "m</div>"
                  : "") +
                (witaTime ? '<div class="text-[11px] text-slate-500">' + escapeHtml(witaTime) + "</div>" : "") +
                "</div>"
            )
            .addTo(historyLayer);
          return;
        }

        bounds.push(latLng);
        var who = pt.participant_name ? escapeHtml(pt.participant_name) : "Unassigned";
        var popupHtml =
          '<div class="text-xs leading-relaxed">' +
          '<div class="font-semibold text-slate-900">' + escapeHtml(pt.campaign_name || "Session") + "</div>" +
          '<div class="text-slate-600">' + who + "</div>" +
          '<div class="mt-1 font-medium">' + escapeHtml(pt.label) + "</div>" +
          '<div class="mt-1 font-mono text-[11px] text-slate-500">' +
          pt.latitude.toFixed(6) + ", " + pt.longitude.toFixed(6) + "</div>" +
          (witaTime ? '<div class="text-[11px] text-slate-500">' + escapeHtml(witaTime) + "</div>" : "") +
          (!isSingleSession && pt.session_id
            ? '<div class="mt-1.5"><a class="text-blue-700 underline" href="/sessions/' +
              encodeURIComponent(pt.session_id) + '">Inspect session</a></div>'
            : "") +
          "</div>";

        if (pt.source === "browser_gps") {
          gpsCount += 1;
          gpsLatest = latLng;
          var isLivePoint = pt.label && pt.label.indexOf("LIVE") === 0;
          latestLabel =
            (isLivePoint ? "LIVE GPS: " : "Last Known GPS: ") +
            pt.latitude.toFixed(6) +
            ", " +
            pt.longitude.toFixed(6) +
            (typeof pt.accuracy_m === "number" ? " (±" + Math.round(pt.accuracy_m) + "m)" : "") +
            (witaTime ? " · " + witaTime : "") +
            (historyCoords.length > 1 ? " · " + historyCoords.length + " history pts" : "");

          var marker = L.circleMarker(latLng, {
            radius: 8,
            color: isLivePoint ? "#0F766E" : "#334155",
            fillColor: isLivePoint ? "#1D4ED8" : "#64748B",
            fillOpacity: 0.9,
            weight: 2.5,
            dashArray: isLivePoint ? null : "3,3"
          })
            .bindPopup(popupHtml)
            .addTo(gpsLayer);

          if (isSingleSession) {
            marker.bindTooltip(escapeHtml(pt.label), { direction: "top", offset: [0, -8] });
          }

          if (typeof pt.accuracy_m === "number" && pt.accuracy_m > 0 && pt.accuracy_m < 50000) {
            L.circle(latLng, {
              radius: pt.accuracy_m,
              color: isLivePoint ? "#1D4ED8" : "#64748B",
              fillColor: isLivePoint ? "#93C5FD" : "#CBD5E1",
              fillOpacity: 0.18,
              weight: 1.2
            }).addTo(gpsLayer);
          }
        } else {
          ipCount += 1;
          L.circleMarker(latLng, {
            radius: 7,
            color: "#92400E",
            fillColor: "#D97706",
            fillOpacity: 0.78,
            weight: 2,
            dashArray: "3,3"
          })
            .bindPopup(popupHtml)
            .addTo(ipLayer);
        }
      });

      if (historyCoords.length >= 2) {
        L.polyline(historyCoords, {
          color: "#2563EB",
          weight: 3,
          opacity: 0.65,
          dashArray: "6,4"
        }).addTo(historyLayer);
      }

      lastBounds = bounds;
      latestGpsLatLng = gpsLatest;

      if (countEl) {
        if (isSingleSession && latestLabel) {
          countEl.textContent = latestLabel;
        } else if (isSingleSession && ipCount > 0) {
          countEl.textContent = "Showing IP approximate location (waiting for authorized GPS coordinates)";
        } else if (isSingleSession) {
          countEl.textContent = "No location coordinates recorded for this session yet.";
        } else {
          countEl.textContent =
            "IP approximate points: " + ipCount + " | Authorized GPS points: " + gpsCount;
        }
      }

      if (!hasCentered) {
        fitViewport(false);
      } else if (isSingleSession && !userInteracted && latestGpsLatLng) {
        map.panTo(latestGpsLatLng, { animate: true });
      }
    }

    function fetchAndRender() {
      if (!apiUrl) return;
      fetch(apiUrl, { credentials: "same-origin" })
        .then(function (r) {
          if (!r.ok) throw new Error("Failed to load geo points");
          return r.json();
        })
        .then(renderPoints)
        .catch(function () {});
    }

    if (inlinePointsRaw) {
      try {
        renderPoints(JSON.parse(inlinePointsRaw));
      } catch (_) {}
    } else if (apiUrl) {
      fetchAndRender();
      window.addEventListener("bsap:event", function (evt) {
        var detail = evt.detail;
        if (!detail) return;
        if (sseSessionFilter && detail.session_id && detail.session_id !== sseSessionFilter) {
          return;
        }
        if (
          detail.event_type === "browser_collected" ||
          detail.event_type === "geolocation_permission_result" ||
          detail.event_type === "geolocation_updated" ||
          detail.event_type === "geolocation_checked" ||
          detail.event_type === "session_background" ||
          detail.event_type === "session_resumed" ||
          detail.event_type === "session_stale" ||
          detail.event_type === "session_disconnected" ||
          detail.event_type === "session_completed"
        ) {
          fetchAndRender();
        }
      });
    }
  }

  document.addEventListener("DOMContentLoaded", function () {
    document.querySelectorAll("[data-geo-map]").forEach(initMapElement);
  });
})();
