"""Modular sub-views for JunksCleaner Disk Space management."""

from .deep_cleanup_tab import DeepCleanupTab
from .duplicate_cleanup_tab import DuplicateCleanupTab
from .large_files_tab import LargeFilesTab
from .space_analysis_tab import SpaceAnalysisTab

__all__ = [
    "DeepCleanupTab",
    "DuplicateCleanupTab",
    "LargeFilesTab",
    "SpaceAnalysisTab",
]
