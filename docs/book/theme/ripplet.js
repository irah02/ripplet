// The guide's title leads back to the landing page, which is index.html.
{
    const title = document.querySelector(".menu-title");
    if (title) {
        const home = document.createElement("a");
        home.href = (typeof path_to_root === "string" ? path_to_root : "") + "index.html";
        home.textContent = title.textContent;
        title.replaceChildren(home);
    }
}
