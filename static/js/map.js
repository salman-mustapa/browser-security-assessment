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

  function initMapElement(el) {
    if (typeof L === "undefined") return;

    var tileUrl =
      el.getAttribute("data-tile-url") ||
      "https://server.arcgisonline.com/ArcGIS/rest/services/World_Street_Map/MapServer/tile/{z}/{y}/{x}";
    var apiUrl = el.getAttribute("data-api-url");
    var inlinePointsRaw = el.getAttribute("data-inline-points");

    var map = L.map(el, {
      center: [-2.5, 118.0],
      zoom: 4,
      scrollWheelZoom: false
    });

    var attribution = "&copy; OpenStreetMap contributors";
    if (tileUrl.indexOf("arcgisonline.com") !== -1) {
      attribution = "Tiles &copy; Esri &mdash; Esri, DeLorme, NAVTEQ, TomTom, Intermap";
    } else if (tileUrl.indexOf("cartocdn.com") !== -1) {
      attribution = "&copy; OpenStreetMap contributors &copy; CARTO";
    }

    var tileOpts = {
      maxZoom: 19,
      attribution: attribution
    };
    if (tileUrl.indexOf("{s}") !== -1) {
      tileOpts.subdomains = "abcd";
    }
    L.tileLayer(tileUrl, tileOpts).addTo(map);

    var ipLayer = L.layerGroup().addTo(map);
    var gpsLayer = L.layerGroup().addTo(map);

    var countEl = document.querySelector('[data-map-counts="' + el.id + '"]');
    var toggleIp = document.querySelector('[data-map-toggle-ip="' + el.id + '"]');
    var toggleGps = document.querySelector('[data-map-toggle-gps="' + el.id + '"]');

    if (toggleIp) {
      toggleIp.addEventListener("change", function () {
        if (toggleIp.checked) map.addLayer(ipLayer);
        else map.removeLayer(ipLayer);
      });
    }
    if (toggleGps) {
      toggleGps.addEventListener("change", function () {
        if (toggleGps.checked) map.addLayer(gpsLayer);
        else map.removeLayer(gpsLayer);
      });
    }

    function renderPoints(points) {
      ipLayer.clearLayers();
      gpsLayer.clearLayers();

      var bounds = [];
      var ipCount = 0;
      var gpsCount = 0;

      (points || []).forEach(function (pt) {
        if (typeof pt.latitude !== "number" || typeof pt.longitude !== "number") return;
        var latLng = [pt.latitude, pt.longitude];
        bounds.push(latLng);

        var who = pt.participant_name ? escapeHtml(pt.participant_name) : "Unassigned";
        var witaTime = "";
        if (pt.recorded_at) {
          try {
            witaTime =
              new Intl.DateTimeFormat("en-GB", {
                timeZone: "Asia/Makassar",
                day: "2-digit",
                month: "short",
                year: "numeric",
                hour: "2-digit",
                minute: "2-digit",
                second: "2-digit",
                hour12: false
              }).format(new Date(pt.recorded_at)) + " WITA";
          } catch (_) {
            witaTime = pt.recorded_at;
          }
        }
        var popupHtml =
          '<div class="text-xs leading-relaxed">' +
          '<div class="font-semibold text-slate-900">' + escapeHtml(pt.campaign_name || "Session") + "</div>" +
          '<div class="text-slate-600">' + who + "</div>" +
          '<div class="mt-1 font-medium">' + escapeHtml(pt.label) + "</div>" +
          '<div class="mt-1 font-mono text-[11px] text-slate-500">' +
          pt.latitude.toFixed(5) + ", " + pt.longitude.toFixed(5) + "</div>" +
          (witaTime ? '<div class="text-[11px] text-slate-500">' + escapeHtml(witaTime) + "</div>" : "") +
          (pt.session_id
            ? '<div class="mt-1.5"><a class="text-blue-700 underline" href="/sessions/' +
              encodeURIComponent(pt.session_id) + '">Inspect session</a></div>'
            : "") +
          "</div>";

        if (pt.source === "browser_gps") {
          gpsCount += 1;
          L.circleMarker(latLng, {
            radius: 7,
            color: "#1E40AF",
            fillColor: "#1D4ED8",
            fillOpacity: 0.85,
            weight: 2
          })
            .bindPopup(popupHtml)
            .addTo(gpsLayer);

          if (typeof pt.accuracy_m === "number" && pt.accuracy_m > 0 && pt.accuracy_m < 50000) {
            L.circle(latLng, {
              radius: pt.accuracy_m,
              color: "#1D4ED8",
              fillColor: "#93C5FD",
              fillOpacity: 0.15,
              weight: 1
            }).addTo(gpsLayer);
          }
        } else {
          ipCount += 1;
          L.circleMarker(latLng, {
            radius: 7,
            color: "#92400E",
            fillColor: "#D97706",
            fillOpacity: 0.75,
            weight: 2,
            dashArray: "3,3"
          })
            .bindPopup(popupHtml)
            .addTo(ipLayer);
        }
      });

      if (countEl) {
        countEl.textContent =
          "IP approximate points: " + ipCount + " | Authorized GPS points: " + gpsCount;
      }

      if (bounds.length === 1) {
        map.setView(bounds[0], 11);
      } else if (bounds.length > 1) {
        map.fitBounds(bounds, { padding: [32, 32], maxZoom: 12 });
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
        if (
          !detail ||
          detail.event_type === "browser_collected" ||
          detail.event_type === "geolocation_permission_result" ||
          detail.event_type === "geolocation_updated" ||
          detail.event_type === "geolocation_checked"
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
