package com.stykanimate.app.draw

import com.stykanimate.app.design.QuickTool

/**
 * Draw's tools (brush, eraser, fill, select and move, shapes), each a registry command, in the order its bar shows them.
 * The Draw workspace (its bar, its pill, its brush values) is the Draw and Build task's.
 */
val DRAW_TOOLS: List<QuickTool> = listOf("drawing-brush", "drawing-eraser", "drawing-fill", "drawing-lasso", "drawing-shape").map(::QuickTool)
