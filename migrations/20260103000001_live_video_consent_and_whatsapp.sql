-- Migration 3: Explicit live video transmission consent & configurable WhatsApp contact action

ALTER TABLE campaigns ADD COLUMN whatsapp_number TEXT NULL;
ALTER TABLE campaigns ADD COLUMN whatsapp_message TEXT NULL;

ALTER TABLE assessment_sessions ADD COLUMN live_video_authorized INTEGER NOT NULL DEFAULT 0
    CHECK (live_video_authorized IN (0, 1));
ALTER TABLE assessment_sessions ADD COLUMN live_video_authorized_at TEXT NULL;
