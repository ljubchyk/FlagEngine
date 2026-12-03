const q = document.getElementById("q");
const tabs = document.querySelectorAll("[data-tab]");
const rows = document.querySelectorAll("tr[data-key]");
const empty = document.getElementById("empty");

let status = "0";

function filter() {
    const text = q.value.trim().toLowerCase();
    let shown = 0;
    for (const row of rows) {
        const byStatus = status === "2" || row.dataset.status === status;
        const byKey = row.dataset.key.includes(text);
        row.hidden = !(byStatus && byKey);
        if (!row.hidden) shown++;
    }

    empty.hidden = shown !== 0;
}

for (const t of tabs) {
    t.onclick = () => {
        status = t.dataset.status;
        for (const x of tabs) x.classList.toggle("active", x.dataset.status === status);
        filter();
    };
}

q.oninput = filter;
q.value = "";
filter();