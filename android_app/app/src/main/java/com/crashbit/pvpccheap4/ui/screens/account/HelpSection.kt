package com.crashbit.pvpccheap4.ui.screens.account

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.crashbit.pvpccheap4.R

/** The questions people ask, each with its answer; the first one is how to start */
private val questions = listOf(
    R.string.help_q1 to R.string.help_a1,
    R.string.help_q2 to R.string.help_a2,
    R.string.help_q3 to R.string.help_a3,
    R.string.help_q4 to R.string.help_a4,
    R.string.help_q5 to R.string.help_a5,
    R.string.help_q6 to R.string.help_a6,
    R.string.help_q7 to R.string.help_a7
)

@Composable
fun HelpSection() {
    // One answer open at a time; it starts with how to begin
    var open by rememberSaveable { mutableIntStateOf(0) }
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text(
            stringResource(R.string.help_subtitle),
            style = MaterialTheme.typography.titleMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )
        questions.forEachIndexed { index, (question, answer) ->
            Card(
                modifier = Modifier
                    .fillMaxWidth()
                    .clickable { open = if (open == index) -1 else index },
                colors = CardDefaults.cardColors(
                    containerColor = MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.5f)
                )
            ) {
                Column(Modifier.padding(16.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(
                            stringResource(question),
                            style = MaterialTheme.typography.titleMedium,
                            fontWeight = FontWeight.Medium,
                            modifier = Modifier.weight(1f)
                        )
                        Icon(
                            painterResource(R.drawable.ic_arrow_drop_down),
                            contentDescription = null,
                            modifier = Modifier.rotate(if (open == index) 180f else 0f)
                        )
                    }
                    AnimatedVisibility(visible = open == index) {
                        Text(
                            stringResource(answer),
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.padding(top = 8.dp)
                        )
                    }
                }
            }
        }
    }
}
