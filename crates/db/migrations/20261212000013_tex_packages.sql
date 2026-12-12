-- The TeX Live package catalog, loaded from the compile image's texlive.tlpdb
-- (`texink-cli packages import`). Read-only for the application.
CREATE TABLE tex_packages (
    name        text PRIMARY KEY,
    title       text NOT NULL,
    description text NOT NULL,
    topics      text[] NOT NULL DEFAULT '{}',
    license     text,
    version     text,
    ctan        text,
    -- .sty and .cls file names the package provides.
    provides    text[] NOT NULL DEFAULT '{}',
    search      tsvector GENERATED ALWAYS AS (
        setweight(to_tsvector('simple', name), 'A') ||
        setweight(to_tsvector('english', title), 'B') ||
        setweight(to_tsvector('english', description), 'C')
    ) STORED
);

CREATE INDEX tex_packages_search ON tex_packages USING gin (search);

-- File name (`tikz-cd.sty`) to package, for "which package provides this?".
CREATE TABLE tex_package_files (
    file    text NOT NULL,
    package text NOT NULL REFERENCES tex_packages (name) ON DELETE CASCADE,
    PRIMARY KEY (file, package)
);
