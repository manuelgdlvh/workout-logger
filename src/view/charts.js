const exercise = document.querySelector("#exercise");
const metric = document.querySelector("#metric");
const from = document.querySelector("#from");
const to = document.querySelector("#to");
const chart = document.querySelector("#chart");
const axis = document.querySelector("#axis");
const plot = document.querySelector("#plot");
const chartStatus = document.querySelector("#chart-status");
const detail = document.querySelector("#measurement-detail");
const historyList = document.querySelector("#history");
const historyCount = document.querySelector("#history-count");
const historyEmpty = document.querySelector("#history-empty");
const dateHistoryList = document.querySelector("#date-history");
const dateHistoryCount = document.querySelector("#date-history-count");
const dateHistoryEmpty = document.querySelector("#date-history-empty");
const historyDate = document.querySelector("#history-date");
const clearHistoryDate = document.querySelector("#clear-history-date");
const exerciseSettings = document.querySelector("#exercise-settings");
const editors = exerciseSettings.querySelectorAll(".exercise-editor");
const measurementTemplate = document.querySelector("#measurement-template");
const exerciseOptions = [...exercise.options].filter(option => option.value);
const exerciseNames = new Map(exerciseOptions.map(option => [option.value, option.textContent]));
const dateTime = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });
const shortDate = new Intl.DateTimeFormat(undefined, { month: "short", day: "numeric" });
const number = new Intl.NumberFormat(undefined, { maximumFractionDigits: 2 });
const units = { weight: "kg", sets: "sets", reps: "reps" };
const steps = 4;
let selected = null;
let progressItems = [];
let progressRequest;
let dateRequest;

function localDay(date) {
    return [
        date.getFullYear(),
        String(date.getMonth() + 1).padStart(2, "0"),
        String(date.getDate()).padStart(2, "0")
    ].join("-");
}

function makeMeasurement(lift, linkable = false) {
    const row = measurementTemplate.content.firstElementChild.cloneNode(true);
    if (linkable) row.id = "measurement-" + lift.id;
    row.querySelector("h3").textContent = exerciseNames.get(lift.exercise_id) ?? "Exercise";
    row.querySelector(".measurement-weight").textContent = number.format(lift.weight_kg) + " kg";
    const date = new Date(lift.created_at * 1000);
    const time = row.querySelector("time");
    if (Number.isFinite(date.getTime())) {
        time.dateTime = date.toISOString();
        time.textContent = dateTime.format(date);
    } else {
        time.textContent = "Measurement " + lift.id;
    }
    const rir = row.querySelector(".measurement-rir");
    rir.hidden = lift.rir === null;
    if (!rir.hidden) rir.textContent = lift.rir + " reps in reserve";
    const sets = lift.series.map(set => set.reps + " reps × " + number.format(set.weight_kg) + " kg");
    row.querySelector(".measurement-sets").textContent = sets.join(" · ");
    row.querySelector(".measurement-notes").textContent = lift.notes;
    const [editForm, noteForm, deleteForm] = row.querySelectorAll("form");
    const liftPath = "/lifts/" + encodeURIComponent(lift.id);
    editForm.action = liftPath + "/edit";
    noteForm.action = liftPath + "/notes";
    deleteForm.action = liftPath + "/delete";
    const options = editForm.elements.namedItem("exercise_id");
    options.append(...exerciseOptions.map(option => option.cloneNode(true)));
    options.value = lift.exercise_id;
    noteForm.elements.namedItem("note").value = lift.notes;
    noteForm.parentElement.querySelector("summary").textContent = lift.notes ? "Edit note" : "Add note";
    return {
        row,
        date,
        weight: lift.weight_kg,
        sets: lift.series.length,
        reps: lift.series.reduce((count, set) => count + set.reps, 0)
    };
}

// Each boundary can have a different UTC offset on a daylight-saving transition.
function dateOffset(day, nextDay = false) {
    const utc = new Date(day + "T00:00:00Z");
    if (nextDay) utc.setUTCDate(utc.getUTCDate() + 1);
    const local = new Date(utc.toISOString().split("T")[0] + "T00:00:00");
    return (utc.getTime() - local.getTime()) / 60000;
}

async function getJson(path, params, signal) {
    const response = await fetch(path + "?" + params, { signal, cache: "no-store" });
    if (!response.ok) throw new Error("Request failed with status " + response.status);
    return response.json();
}

const today = new Date();
from.value = today.getFullYear() + "-01-01";
to.value = localDay(today);
const requested = new URLSearchParams(location.search).get("exercise");
exercise.value = exerciseNames.has(requested) ? requested : "";
exercise.disabled = exerciseOptions.length === 0;

function metricValue(item) {
    const value = item[metric.value];
    return Number.isFinite(value) && value >= 0 ? value : 0;
}

function axisStep(peak) {
    const requested = Math.max(peak / steps, metric.value === "weight" ? 0.25 : 1);
    const magnitude = 10 ** Math.floor(Math.log10(requested));
    const normalized = requested / magnitude;
    const factor = [1, 2, 5, 10].find(candidate => candidate >= normalized) || 10;
    return factor * magnitude;
}

function showSelection(item, button) {
    if (selected) {
        selected.row.removeAttribute("data-selected");
        plot.querySelector('[aria-pressed="true"]')?.setAttribute("aria-pressed", "false");
    }
    selected = item;
    item.row.setAttribute("data-selected", "");
    button.setAttribute("aria-pressed", "true");
    item.row.scrollIntoView({ block: "nearest" });
    detail.textContent = dateTime.format(item.date) + " · " +
        item.row.querySelector(".measurement-sets").textContent;
}

async function loadDateHistory() {
    dateRequest?.abort();
    const day = historyDate.value;
    dateHistoryList.replaceChildren();
    dateHistoryList.hidden = true;
    dateHistoryCount.textContent = "";
    dateHistoryEmpty.hidden = !day;
    clearHistoryDate.hidden = !day;
    if (!day) return;

    dateHistoryEmpty.textContent = "Loading measurements…";
    const request = new AbortController();
    dateRequest = request;
    try {
        const params = new URLSearchParams({
            date: day,
            from_offset: dateOffset(day),
            to_offset: dateOffset(day, true)
        });
        const lifts = await getJson("/lifts", params, request.signal);
        if (request.signal.aborted) return;
        const cards = document.createDocumentFragment();
        for (const lift of lifts) cards.append(makeMeasurement(lift).row);
        dateHistoryList.append(cards);
        dateHistoryList.hidden = lifts.length === 0;
        dateHistoryList.scrollTop = 0;
        dateHistoryCount.textContent = number.format(lifts.length);
        dateHistoryEmpty.textContent = "No measurements on this date.";
        dateHistoryEmpty.hidden = lifts.length > 0;
    } catch {
        if (!request.signal.aborted) dateHistoryEmpty.textContent = "Could not load measurements for this date.";
    }
}

function updateExerciseSettings() {
    exerciseSettings.hidden = !exercise.value;
    for (const editor of editors) {
        editor.hidden = editor.dataset.exercise !== exercise.value;
    }
}

function renderChart() {
    selected?.row.removeAttribute("data-selected");
    selected = null;
    detail.textContent = "";
    plot.replaceChildren();
    axis.replaceChildren();
    chart.hidden = progressItems.length === 0;
    if (chart.hidden) return;

    chartStatus.textContent = metric.selectedOptions[0].textContent + " per measurement";
    const peak = progressItems.reduce((result, item) => Math.max(result, metricValue(item)), 0);
    const roundedCeiling = axisStep(peak) * steps;
    const ceiling = Number.isFinite(roundedCeiling) ? roundedCeiling : peak;
    for (let tick = steps; tick >= 0; tick--) {
        const label = document.createElement("span");
        label.textContent = number.format(ceiling * (tick / steps));
        axis.append(label);
    }

    for (const item of [...progressItems].reverse()) {
        const value = metricValue(item);
        const column = document.createElement("div");
        column.className = "column";
        const slot = document.createElement("div");
        slot.className = "bar-slot";
        const bar = document.createElement("button");
        bar.type = "button";
        bar.className = "bar";
        bar.style.setProperty("--height", (100 * (value / ceiling)) + "%");
        const label = value === 1 && metric.value === "sets" ? "set" :
            value === 1 && metric.value === "reps" ? "rep" : units[metric.value];
        bar.title = dateTime.format(item.date) + " · " + number.format(value) + " " + label;
        bar.setAttribute("aria-label", bar.title);
        bar.setAttribute("aria-pressed", "false");
        bar.addEventListener("click", () => showSelection(item, bar));
        const date = document.createElement("span");
        date.className = "bar-label";
        date.setAttribute("aria-hidden", "true");
        date.textContent = shortDate.format(item.date);
        slot.append(bar);
        column.append(slot, date);
        plot.append(column);
    }
}

function progressParams(measurementId) {
    const params = new URLSearchParams();
    if (exercise.value) params.set("exercise_id", exercise.value);
    if (from.value) {
        params.set("from", from.value);
        params.set("from_offset", dateOffset(from.value));
    }
    if (to.value) {
        params.set("to", to.value);
        params.set("to_offset", dateOffset(to.value, true));
    }
    if (measurementId) params.set("measurement_id", measurementId);
    return params;
}

async function loadProgress(measurementId) {
    progressRequest?.abort();
    updateExerciseSettings();
    progressItems = [];
    renderChart();
    historyList.replaceChildren();
    historyList.hidden = true;
    historyCount.textContent = "";
    historyEmpty.hidden = true;
    if (from.value && to.value && from.value > to.value) {
        chartStatus.textContent = "The start date must be on or before the end date.";
        return;
    }
    if (!exerciseOptions.length) {
        chartStatus.textContent = "No exercises have been logged yet.";
        historyEmpty.textContent = "No measurements have been logged yet.";
        historyEmpty.hidden = false;
        return;
    }

    chartStatus.textContent = "Loading measurements…";
    const request = new AbortController();
    progressRequest = request;
    try {
        let progress = await getJson("/progress", progressParams(measurementId), request.signal);
        if (request.signal.aborted) return;
        exercise.value = progress.exercise_id ?? exerciseOptions[0].value;
        updateExerciseSettings();

        const linked = progress.lifts.find(lift => lift.id === measurementId);
        if (linked) {
            const day = localDay(new Date(linked.created_at * 1000));
            const outside = (from.value && day < from.value) || (to.value && day > to.value);
            if (outside) {
                if (from.value && day < from.value) from.value = day;
                if (to.value && day > to.value) to.value = day;
                progress = await getJson("/progress", progressParams(), request.signal);
                if (request.signal.aborted) return;
            }
        }

        const cards = document.createDocumentFragment();
        progressItems = progress.lifts
            .filter(lift => Number.isFinite(new Date(lift.created_at * 1000).getTime()))
            .map(lift => makeMeasurement(lift, true));
        for (const item of progressItems) cards.append(item.row);
        historyList.append(cards);
        historyList.hidden = progressItems.length === 0;
        historyCount.textContent = number.format(progressItems.length);
        historyEmpty.textContent = "No measurements in this date range.";
        historyEmpty.hidden = progressItems.length > 0;
        chartStatus.textContent = "No measurements for this exercise in the selected range.";
        renderChart();
        if (linked) document.getElementById("measurement-" + linked.id)?.scrollIntoView({ block: "nearest" });
    } catch {
        if (!request.signal.aborted) chartStatus.textContent = "Could not load progress.";
    }
}

for (const control of [exercise, from, to]) {
    control.addEventListener("change", () => loadProgress());
}
metric.addEventListener("change", renderChart);
try {
    historyDate.value = sessionStorage.getItem("workout-measurement-date") ?? "";
} catch {
    // The filter also works when browser storage is disabled.
}
document.querySelector("#date-history-panel").hidden = false;
loadDateHistory();
function updateHistoryDate() {
    try {
        sessionStorage.setItem("workout-measurement-date", historyDate.value);
    } catch {
        // The filter also works when browser storage is disabled.
    }
    loadDateHistory();
}
historyDate.addEventListener("change", updateHistoryDate);
clearHistoryDate.addEventListener("click", () => {
    historyDate.value = "";
    updateHistoryDate();
    historyDate.focus();
});
const syncForm = document.querySelector("#sync-form");
const syncButton = syncForm.querySelector("button");
const syncStatus = document.querySelector("#sync-status");
syncForm.addEventListener("submit", () => {
    syncForm.elements.namedItem("exercise").value = exercise.value;
    syncButton.disabled = true;
    syncStatus.textContent = "Syncing…";
});
window.addEventListener("pageshow", event => {
    if (event.persisted && syncButton.disabled) {
        syncButton.disabled = false;
        syncStatus.textContent = "";
    }
});
document.addEventListener("submit", event => {
    const message = event.target.dataset.confirm;
    if (message && !window.confirm(message)) event.preventDefault();
});
const linkedId = exercise.value ? /^#measurement-(-?\d+)$/.exec(location.hash)?.[1] : undefined;
loadProgress(linkedId);
