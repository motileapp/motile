-- Each project's dictionary for dictation, as JSON: the terms and what they are misheard as.
ALTER TABLE projects ADD COLUMN voice_words TEXT;
