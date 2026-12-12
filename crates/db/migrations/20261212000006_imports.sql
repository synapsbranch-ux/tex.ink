-- Uploads also carry zip imports, which have no project yet.
ALTER TABLE uploads ALTER COLUMN project_id DROP NOT NULL;
ALTER TABLE uploads ADD COLUMN purpose text NOT NULL DEFAULT 'file'
    CHECK (purpose IN ('file', 'import'));
ALTER TABLE uploads ADD CONSTRAINT uploads_purpose_project
    CHECK ((purpose = 'import') = (project_id IS NULL));
